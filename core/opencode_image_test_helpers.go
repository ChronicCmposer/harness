package main

import (
	"archive/tar"
	"bufio"
	"compress/gzip"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

const (
	bundledModel = "/config/opencode/plugins/magic-context/models/Xenova/all-MiniLM-L6-v2"
	modelLinkRel = "/data/models/Xenova/all-MiniLM-L6-v2"
)

type pinData struct {
	Name    string `json:"name"`
	Version string `json:"version"`
	Binary  string `json:"binary"`
}

func readPin(t *testing.T, name string) pinData {
	t.Helper()
	var pin pinData
	readJSONFile(t, resolveTestPath(t, filepath.Join("third_party", name, "pin.json")), &pin)
	if pin.Name == "" || pin.Version == "" {
		t.Fatalf("third_party/%s/pin.json is missing name or version: %+v", name, pin)
	}
	return pin
}

func pinBinary(pin pinData) string {
	if pin.Binary != "" {
		return pin.Binary
	}
	return pin.Name
}

func findTransformersBundle(distDir string) (string, error) {
	var found string
	err := filepath.WalkDir(distDir, func(path string, d os.DirEntry, err error) error {
		if err != nil {
			return err
		}
		if found != "" {
			return nil
		}
		base := d.Name()
		if !d.IsDir() && strings.HasPrefix(base, "transformers.node-") && strings.HasSuffix(base, ".js") {
			found = path
		}
		return nil
	})
	if err != nil {
		return "", fmt.Errorf("locate transformers bundle under %s: %w", distDir, err)
	}
	if found == "" {
		return "", fmt.Errorf("plugin's transformers bundle was not found under dist/ (P3 patch check)")
	}
	return found, nil
}

func resolveTestPath(t *testing.T, path string) string {
	t.Helper()
	if filepath.IsAbs(path) {
		return path
	}
	testSrcDir := os.Getenv("TEST_SRCDIR")
	testWorkspace := os.Getenv("TEST_WORKSPACE")
	if testSrcDir == "" || testWorkspace == "" {
		t.Fatalf("cannot resolve runfile %q: TEST_SRCDIR and TEST_WORKSPACE must be set", path)
	}
	return filepath.Join(testSrcDir, testWorkspace, path)
}

func bwrapBaseArgs(root string) []string {
	return []string{
		"--unshare-user-try",
		"--bind", root, "/",
		"--dev", "/dev",
		"--proc", "/proc",
		"--tmpfs", "/tmp",
		"--clearenv",
		"--setenv", "BRAVE_API_KEY", "brave-test-key",
		"--setenv", "HOME", "/root",
		"--setenv", "PATH", "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
		"--setenv", "MAGIC_CONTEXT_STORAGE_DIR", "/data",
		"--setenv", "ORT_DISABLE_TELEMETRY", "1",
		"--setenv", "XDG_CACHE_HOME", "/cache",
		"--setenv", "XDG_CONFIG_HOME", "/config",
		"--setenv", "XDG_DATA_HOME", "/data",
		"--setenv", "XDG_STATE_HOME", "/state",
		"--chdir", "/",
	}
}

func assertImageEnv(t *testing.T, imageDir string) {
	t.Helper()

	var index struct {
		Manifests []struct {
			Digest string `json:"digest"`
		} `json:"manifests"`
	}
	readJSONFile(t, filepath.Join(imageDir, "index.json"), &index)
	if len(index.Manifests) == 0 {
		t.Fatalf("image index %s has no manifests", imageDir)
	}

	var manifest struct {
		Config struct {
			Digest string `json:"digest"`
		} `json:"config"`
	}
	readJSONFile(t, ociBlobPath(t, imageDir, index.Manifests[0].Digest), &manifest)
	if manifest.Config.Digest == "" {
		t.Fatalf("image manifest has no config digest")
	}

	var imageConfig struct {
		Config struct {
			Env []string `json:"Env"`
		} `json:"config"`
	}
	readJSONFile(t, ociBlobPath(t, imageDir, manifest.Config.Digest), &imageConfig)

	env := make(map[string]string, len(imageConfig.Config.Env))
	for _, entry := range imageConfig.Config.Env {
		key, value, ok := strings.Cut(entry, "=")
		if !ok {
			t.Fatalf("image env entry %q is not KEY=VALUE", entry)
		}
		env[key] = value
	}

	want := map[string]string{
		"LANG":            "en_US.UTF-8",
		"LC_ALL":          "en_US.UTF-8",
		"PATH":            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
		"XDG_DATA_HOME":   "/data",
		"XDG_STATE_HOME":  "/state",
		"XDG_CACHE_HOME":  "/cache",
		"XDG_CONFIG_HOME": "/config",
	}
	for key, value := range want {
		if got := env[key]; got != value {
			t.Fatalf("image env %s = %q, want %q (full env: %v)", key, got, value, imageConfig.Config.Env)
		}
	}
}

func ociBlobPath(t *testing.T, imageDir, digest string) string {
	t.Helper()
	hex, ok := strings.CutPrefix(digest, "sha256:")
	if !ok || hex == "" || strings.ContainsAny(hex, "/\\") {
		t.Fatalf("unsupported OCI digest %q", digest)
	}
	return filepath.Join(imageDir, "blobs", "sha256", hex)
}

func readJSONFile(t *testing.T, path string, value any) {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", path, err)
	}
	if err := json.Unmarshal(data, value); err != nil {
		t.Fatalf("parse %s: %v", path, err)
	}
}

func runBwrap(t *testing.T, bwrap, root string, extra ...string) (string, error) {
	t.Helper()
	args := append(bwrapBaseArgs(root), extra...)
	out, err := exec.Command(bwrap, args...).CombinedOutput()
	return string(out), err
}

func runBwrapWithInput(t *testing.T, bwrap, root, input string, extra ...string) (string, error) {
	t.Helper()
	args := append(bwrapBaseArgs(root), extra...)
	cmd := exec.Command(bwrap, args...)
	cmd.Stdin = strings.NewReader(input)
	out, err := cmd.CombinedOutput()
	return string(out), err
}

func extractLayer(t *testing.T, tarPath, root string) {
	t.Helper()
	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open layer %s: %v", tarPath, err)
	}
	defer f.Close()

	br := bufio.NewReader(f)
	magic, err := br.Peek(2)
	if err != nil && err != io.EOF {
		t.Fatalf("peek layer %s: %v", tarPath, err)
	}
	var reader io.Reader = br
	if len(magic) == 2 && magic[0] == 0x1f && magic[1] == 0x8b {
		gz, err := gzip.NewReader(br)
		if err != nil {
			t.Fatalf("gzip reader for layer %s: %v", tarPath, err)
		}
		defer gz.Close()
		reader = gz
	}

	tr := tar.NewReader(reader)
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatalf("read layer %s: %v", tarPath, err)
		}

		name := hdr.Name
		if filepath.IsAbs(name) {
			t.Fatalf("layer %s contains an absolute entry name %q", tarPath, name)
		}
		clean := filepath.Clean(name)
		if clean == ".." || strings.HasPrefix(clean, "../") {
			t.Fatalf("layer %s contains a path traversal entry %q", tarPath, name)
		}
		dest := filepath.Join(root, clean)

		switch hdr.Typeflag {
		case tar.TypeXGlobalHeader:
		case tar.TypeDir:
			if err := os.MkdirAll(dest, 0o755); err != nil {
				t.Fatalf("mkdir %s: %v", dest, err)
			}
			if err := os.Chmod(dest, tarFileMode(hdr.Mode)); err != nil {
				t.Fatalf("chmod dir %s: %v", dest, err)
			}
		case tar.TypeReg:
			if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
				t.Fatalf("mkdir parent of %s: %v", dest, err)
			}
			out, err := os.Create(dest)
			if err != nil {
				t.Fatalf("create %s: %v", dest, err)
			}
			if _, err := io.Copy(out, tr); err != nil {
				out.Close()
				t.Fatalf("extract %s: %v", dest, err)
			}
			if err := out.Close(); err != nil {
				t.Fatalf("close %s: %v", dest, err)
			}
			if err := os.Chmod(dest, tarFileMode(hdr.Mode)); err != nil {
				t.Fatalf("chmod file %s: %v", dest, err)
			}
		case tar.TypeSymlink:
			if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
				t.Fatalf("mkdir parent of %s: %v", dest, err)
			}
			if err := os.Remove(dest); err != nil && !os.IsNotExist(err) {
				t.Fatalf("remove existing %s: %v", dest, err)
			}
			if err := os.Symlink(hdr.Linkname, dest); err != nil {
				t.Fatalf("symlink %s -> %s: %v", dest, hdr.Linkname, err)
			}
		case tar.TypeLink:
			if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
				t.Fatalf("mkdir parent of %s: %v", dest, err)
			}
			if err := os.Remove(dest); err != nil && !os.IsNotExist(err) {
				t.Fatalf("remove existing %s: %v", dest, err)
			}
			linkName := filepath.Clean(hdr.Linkname)
			if filepath.IsAbs(hdr.Linkname) || linkName == ".." || strings.HasPrefix(linkName, "../") {
				t.Fatalf("layer %s hardlink %q has unsafe target %q", tarPath, name, hdr.Linkname)
			}
			if err := os.Link(filepath.Join(root, linkName), dest); err != nil {
				t.Fatalf("hardlink %s -> %s: %v", dest, linkName, err)
			}
		default:
			t.Fatalf("layer %s has unsupported entry type %q for %q", tarPath, hdr.Typeflag, name)
		}
	}
}

func tarFileMode(mode int64) os.FileMode {
	fm := os.FileMode(mode & 0o777)
	if mode&0o4000 != 0 {
		fm |= os.ModeSetuid
	}
	if mode&0o2000 != 0 {
		fm |= os.ModeSetgid
	}
	if mode&0o1000 != 0 {
		fm |= os.ModeSticky
	}
	return fm
}
