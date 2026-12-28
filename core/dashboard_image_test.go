package main

import (
	"bytes"
	"debug/elf"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
)

var dashboardExpectedFiles = map[string]os.FileMode{
	"bin/dashboard":                     0o555,
	"bin/opencode-cli-shim":             0o555,
	"etc/group":                         0o644,
	"etc/passwd":                        0o644,
	"etc/ssl/certs/ca-certificates.crt": 0o644,
}

var dashboardExpectedSymlinks = map[string]string{
	"bin/opencode":     "/bin/opencode-cli-shim",
	"etc/ssl/cert.pem": "/etc/ssl/certs/ca-certificates.crt",
}

var dashboardExpectedDirs = map[string]os.FileMode{
	"cache":    0o755,
	"config":   0o755,
	"data":     0o755,
	"root":     0o755,
	"root/dev": 0o755,
	"run":      0o755,
	"state":    0o755,
}

var dashboardAllowedDirs = map[string]bool{
	"bin":           true,
	"cache":         true,
	"config":        true,
	"data":          true,
	"etc":           true,
	"etc/ssl":       true,
	"etc/ssl/certs": true,
	"root":          true,
	"root/dev":      true,
	"run":           true,
	"state":         true,
	"tmp":           true,
}

var dashboardForbiddenPaths = []string{
	"bin/bash",
	"bin/busybox",
	"bin/opencode-cli",
	"bin/sh",
	"lib",
	"lib64",
	"usr",
	"usr/bin",
	"usr/lib",
}

func dashboardImageTestArgs(argv []string) []string {
	var args []string
	for _, arg := range argv {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	return args
}

func TestDashboardImage(t *testing.T) {
	args := dashboardImageTestArgs(os.Args[1:])
	if len(args) != 2 {
		t.Fatalf("expected the dashboard rootfs tar and OCI image directory, got %d: %v", len(args), args)
	}
	rootfsTar := resolveTestPath(t, args[0])
	imageDir := resolveTestPath(t, args[1])

	t.Run("rootfs tar", func(t *testing.T) {
		root := t.TempDir()
		extractLayer(t, rootfsTar, root)
		assertDashboardRootfs(t, root)
	})

	var index struct {
		Manifests []struct {
			Digest string `json:"digest"`
		} `json:"manifests"`
	}
	readJSONFile(t, filepath.Join(imageDir, "index.json"), &index)
	if len(index.Manifests) != 1 {
		t.Fatalf("image index has %d manifests, want 1", len(index.Manifests))
	}

	var manifest struct {
		Config struct {
			Digest string `json:"digest"`
		} `json:"config"`
		Layers []struct {
			Digest string `json:"digest"`
		} `json:"layers"`
	}
	readJSONFile(t, ociBlobPath(t, imageDir, index.Manifests[0].Digest), &manifest)
	if manifest.Config.Digest == "" {
		t.Fatalf("image manifest has no config digest")
	}
	if len(manifest.Layers) != 1 {
		t.Fatalf("image manifest has %d layers, want 1", len(manifest.Layers))
	}

	var imageConfig struct {
		Architecture string `json:"architecture"`
		OS           string `json:"os"`
		Config       struct {
			Env        []string `json:"Env"`
			Entrypoint []string `json:"Entrypoint"`
			Cmd        []string `json:"Cmd"`
		} `json:"config"`
	}
	readJSONFile(t, ociBlobPath(t, imageDir, manifest.Config.Digest), &imageConfig)
	if imageConfig.Architecture != "arm64" {
		t.Fatalf("image architecture = %q, want arm64", imageConfig.Architecture)
	}
	if imageConfig.OS != "linux" {
		t.Fatalf("image os = %q, want linux", imageConfig.OS)
	}
	if want := []string{"/bin/dashboard"}; !reflect.DeepEqual(imageConfig.Config.Entrypoint, want) {
		t.Fatalf("image entrypoint = %v, want %v", imageConfig.Config.Entrypoint, want)
	}
	if want := []string{"--serve", "--host", "127.0.0.1", "9077"}; !reflect.DeepEqual(imageConfig.Config.Cmd, want) {
		t.Fatalf("image cmd = %v, want %v", imageConfig.Config.Cmd, want)
	}

	env := make(map[string]string, len(imageConfig.Config.Env))
	for _, entry := range imageConfig.Config.Env {
		key, value, ok := strings.Cut(entry, "=")
		if !ok {
			t.Fatalf("image env entry %q is not KEY=VALUE", entry)
		}
		env[key] = value
	}
	wantEnv := map[string]string{
		"HOME":                      "/root",
		"MAGIC_CONTEXT_LOG_PATH":    "/state/logs/magic-context.log",
		"MAGIC_CONTEXT_STORAGE_DIR": "/data",
		"PATH":                      "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
		"XDG_CACHE_HOME":            "/cache",
		"XDG_CONFIG_HOME":           "/config",
		"XDG_DATA_HOME":             "/data",
		"XDG_STATE_HOME":            "/state",
	}
	if !reflect.DeepEqual(env, wantEnv) {
		t.Fatalf("image env = %v, want %v", env, wantEnv)
	}
	if _, ok := env["SHELL"]; ok {
		t.Fatalf("image env must not set SHELL")
	}
	for key := range env {
		if strings.Contains(key, "PASSWORD") || strings.Contains(key, "TOKEN") || strings.Contains(key, "SECRET") {
			t.Fatalf("image env contains sensitive key %q", key)
		}
	}

	t.Run("oci layer rootfs", func(t *testing.T) {
		root := t.TempDir()
		for _, layer := range manifest.Layers {
			extractLayer(t, ociBlobPath(t, imageDir, layer.Digest), root)
		}
		assertDashboardRootfs(t, root)
	})
}

func assertDashboardRootfs(t *testing.T, root string) {
	t.Helper()

	for _, forbidden := range dashboardForbiddenPaths {
		if _, err := os.Lstat(filepath.Join(root, filepath.FromSlash(forbidden))); err == nil {
			t.Fatalf("forbidden path /%s is present in the dashboard rootfs", forbidden)
		}
	}

	foundFiles := map[string]bool{}
	foundSymlinks := map[string]bool{}
	foundDirs := map[string]bool{}
	err := filepath.WalkDir(root, func(path string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if path == root {
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return err
		}
		rel = filepath.ToSlash(rel)
		info, err := os.Lstat(path)
		if err != nil {
			return err
		}
		switch {
		case info.Mode()&os.ModeSymlink != 0:
			wantTarget, ok := dashboardExpectedSymlinks[rel]
			if !ok {
				t.Fatalf("unexpected symlink /%s in dashboard rootfs", rel)
			}
			target, err := os.Readlink(path)
			if err != nil {
				t.Fatalf("read symlink /%s: %v", rel, err)
			}
			if target != wantTarget {
				t.Fatalf("symlink /%s -> %s, want %s", rel, target, wantTarget)
			}
			foundSymlinks[rel] = true
		case info.IsDir():
			if !dashboardAllowedDirs[rel] {
				t.Fatalf("unexpected directory /%s in dashboard rootfs", rel)
			}
			if wantMode, ok := dashboardExpectedDirs[rel]; ok {
				if got := info.Mode().Perm(); got != wantMode {
					t.Fatalf("directory /%s has mode %04o, want %04o", rel, got, wantMode)
				}
			}
			if rel == "tmp" {
				if info.Mode().Perm() != 0o777 || info.Mode()&os.ModeSticky == 0 {
					t.Fatalf("directory /tmp has mode %v, want 01777", info.Mode())
				}
			}
			foundDirs[rel] = true
		case info.Mode().IsRegular():
			wantMode, ok := dashboardExpectedFiles[rel]
			if !ok {
				t.Fatalf("unexpected file /%s in dashboard rootfs", rel)
			}
			if got := info.Mode().Perm(); got != wantMode {
				t.Fatalf("file /%s has mode %04o, want %04o", rel, got, wantMode)
			}
			foundFiles[rel] = true
		default:
			t.Fatalf("unsupported entry /%s with mode %v", rel, info.Mode())
		}
		return nil
	})
	if err != nil {
		t.Fatalf("walk dashboard rootfs: %v", err)
	}

	for rel := range dashboardExpectedFiles {
		if !foundFiles[rel] {
			t.Fatalf("missing expected file /%s", rel)
		}
	}
	for rel := range dashboardExpectedSymlinks {
		if !foundSymlinks[rel] {
			t.Fatalf("missing expected symlink /%s", rel)
		}
	}
	for rel := range dashboardExpectedDirs {
		if !foundDirs[rel] {
			t.Fatalf("missing expected directory /%s", rel)
		}
	}
	for rel := range dashboardAllowedDirs {
		if !foundDirs[rel] {
			t.Fatalf("missing expected directory /%s", rel)
		}
	}

	for _, rel := range []string{"bin/dashboard", "bin/opencode-cli-shim"} {
		assertDashboardStaticBinary(t, filepath.Join(root, filepath.FromSlash(rel)), rel)
	}

	cert, err := os.ReadFile(filepath.Join(root, "etc/ssl/certs/ca-certificates.crt"))
	if err != nil {
		t.Fatalf("read CA bundle: %v", err)
	}
	if len(cert) == 0 || !bytes.Contains(cert, []byte("BEGIN CERTIFICATE")) {
		t.Fatalf("CA bundle /etc/ssl/certs/ca-certificates.crt is empty or not PEM")
	}

	passwd, err := os.ReadFile(filepath.Join(root, "etc/passwd"))
	if err != nil {
		t.Fatalf("read etc/passwd: %v", err)
	}
	if !strings.Contains(string(passwd), "root:x:0:0:root:/root:") {
		t.Fatalf("etc/passwd does not define root: %s", passwd)
	}
	group, err := os.ReadFile(filepath.Join(root, "etc/group"))
	if err != nil {
		t.Fatalf("read etc/group: %v", err)
	}
	if !strings.Contains(string(group), "root:x:0:") {
		t.Fatalf("etc/group does not define root: %s", group)
	}
}

func assertDashboardStaticBinary(t *testing.T, path, rel string) {
	t.Helper()
	f, err := elf.Open(path)
	if err != nil {
		t.Fatalf("open /%s as ELF: %v", rel, err)
	}
	defer f.Close()
	if f.Class != elf.ELFCLASS64 || f.Machine != elf.EM_AARCH64 {
		t.Fatalf("/%s ELF class/machine = %v/%v, want ELFCLASS64/AArch64", rel, f.Class, f.Machine)
	}
	for _, prog := range f.Progs {
		if prog.Type == elf.PT_INTERP {
			t.Fatalf("/%s has a PT_INTERP dynamic interpreter", rel)
		}
		if prog.Type == elf.PT_DYNAMIC {
			t.Fatalf("/%s has a PT_DYNAMIC section", rel)
		}
	}
}
