// Image-level smoke test for //core:opencode_image.
//
// This test composes the exact tar layers that make up the image into a
// scratch rootfs, then runs the image under bubblewrap (the same mechanism
// used to verify the image by hand). It checks, in order:
//
//  1. Layer extraction: the eight layers (rootfs, magic-context plugin,
//     onnxruntime, model, config, direnv plugin, direnv config,
//     no-bash-contract plugin) are stream-extracted in image layer order,
//     handling the gzip rootfs and raw magic-context/direnv/no-bash-contract
//     tars, preserving directories, regular files, symlinks, hardlinks, and
//     their modes (0555/0644/0755/01777).
//  2. Storage roots and env: /data, /state, /cache, /config exist mode 0755,
//     the plugin/config tree lives under /config, and the OCI image config
//     declares XDG_DATA_HOME=/data, XDG_STATE_HOME=/state,
//     XDG_CACHE_HOME=/cache, XDG_CONFIG_HOME=/config.
//  3. bwrap preflight: bubblewrap must be installed and able to create a
//     sandbox; otherwise the realistic host cause is reported (fail fast).
//  4. ORT probe install: the onnxruntime-node probe script is written into
//     the composed root.
//  5. P3 marker: the plugin's dist/transformers.node-*.js bundle contains the
//     MAGIC_CONTEXT_INTRA_OP_THREADS patch.
//  6. cgroup thread cap: with a fake cpu.max of "200000 100000" the entrypoint
//     exports MAGIC_CONTEXT_INTRA_OP_THREADS=2 (THREADS=2).
//  7. Seeded model symlink: /data/models/Xenova/all-MiniLM-L6-v2 is a symlink
//     to the bundled model path and that target is a directory.
//  8. Pooling resolution: the seeded resolution.json records "status":"ready"
//     and "pooling":"mean".
//  9. Dangling repair: an intentionally dangling pre-existing model symlink is
//     repaired by re-running the entrypoint, and the repaired link/target are
//     re-asserted.
//  10. Version: /bin/opencode --version reports opencode v2.4.5.
//  11. Direnv: /bin/direnv version reports 2.37.1.
//  12. ORT session: the native onnxruntime-node addon loads and creates a
//     session from the bundled q8 MiniLM model, printing ORT_OK
//     inputs=input_ids.
//  13. Pass log: a message naming the matched version is logged.
//
// bwrap needs user namespaces and mount privileges, which the Bazel sandbox
// can deny, so this target is tagged no-sandbox/local and gated to
// linux/aarch64.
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
	"regexp"
	"strings"
	"testing"
)

const (
	bundledModel = "/config/opencode/plugins/opencode-magic-context/models/Xenova/all-MiniLM-L6-v2"
	modelLinkRel = "/data/models/Xenova/all-MiniLM-L6-v2"
)

var (
	threadsRe = regexp.MustCompile(`(?m)^THREADS=2$`)
	versionRe = regexp.MustCompile(`opencode v2\.4\.5`)
	ortRe     = regexp.MustCompile(`ORT_OK inputs=input_ids`)
)

func TestOpencodeImage(t *testing.T) {
	// Bazel passes the eight layer tars (from BUILD args) plus the OCI image
	// directory ahead of any test flags, so stop at the first flag-like
	// argument. The image directory carries the declared environment, which is
	// checked against the expected XDG roots below.
	var imageArgs []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		imageArgs = append(imageArgs, arg)
	}
	if len(imageArgs) != 9 {
		t.Fatalf("expected eight layer tars in image order (rootfs, magic-context plugin, onnxruntime, model, config, direnv plugin, direnv config, no-bash-contract plugin) plus the OCI image directory, got %d: %v", len(imageArgs), imageArgs)
	}

	layers := make([]string, 8)
	for i, arg := range imageArgs[:8] {
		layers[i] = resolveTestPath(t, arg)
	}
	imageDir := resolveTestPath(t, imageArgs[8])

	root := t.TempDir()
	for _, layer := range layers {
		extractLayer(t, layer, root)
	}

	// The four XDG storage roots must exist in the composed image, writable by
	// the root runtime user so OpenCode and the plugin can create their own
	// subdirectories even without a mounted volume.
	for _, dir := range []string{"data", "state", "cache", "config"} {
		info, err := os.Stat(filepath.Join(root, dir))
		if err != nil || !info.IsDir() {
			t.Fatalf("image storage root /%s is missing or not a directory: %v", dir, err)
		}
		if perm := info.Mode().Perm(); perm != 0o755 {
			t.Fatalf("image storage root /%s has mode %04o, want 0755", dir, perm)
		}
	}

	// The plugin and its config must live under the new config home so OpenCode
	// (XDG_CONFIG_HOME=/config) actually discovers them.
	for _, path := range []string{
		"config/opencode/plugins/opencode-magic-context",
		"config/cortexkit/magic-context.jsonc",
		"config/opencode/plugins/direnv.ts",
		"config/opencode/plugins/no-bash-contract.ts",
		"config/direnv/direnv.toml",
	} {
		if _, err := os.Stat(filepath.Join(root, path)); err != nil {
			t.Fatalf("relocated plugin/config path /%s is missing: %v", path, err)
		}
	}

	direnvInfo, err := os.Stat(filepath.Join(root, "bin/direnv"))
	if err != nil {
		t.Fatalf("bin/direnv is missing from the composed image: %v", err)
	}
	if perm := direnvInfo.Mode().Perm(); perm != 0o555 {
		t.Fatalf("bin/direnv has mode %04o, want 0555", perm)
	}

	direnvToml, err := os.ReadFile(filepath.Join(root, "config/direnv/direnv.toml"))
	if err != nil {
		t.Fatalf("read config/direnv/direnv.toml: %v", err)
	}
	if !strings.Contains(string(direnvToml), "/root/dev/") {
		t.Fatalf("direnv.toml allowlist does not include /root/dev/: %s", direnvToml)
	}

	assertImageEnv(t, imageDir)

	// bwrap must exist before anything can run under it.
	if _, err := exec.LookPath("bwrap"); err != nil {
		t.Fatalf("opencode_image_test: required tool `bwrap` (bubblewrap) is not installed.\n" +
			"This test composes the real image layers and runs /bin/opencode and\n" +
			"onnxruntime-node inside bubblewrap. Install bubblewrap (Debian/Ubuntu:\n" +
			"`apt-get install bubblewrap`; Fedora: `dnf install bubblewrap`) to run it.\n" +
			"The target is gated to linux/aarch64.")
	}

	// bwrap can be installed but still unable to create the user/mount
	// namespaces this test needs. Probe it up front so the failure names the
	// real cause instead of a confusing mount error.
	if out, err := exec.Command("bwrap", "--dev-bind", "/", "/", "true").CombinedOutput(); err != nil {
		t.Fatalf("opencode_image_test: bubblewrap cannot create a sandbox on this host.\n"+
			"Enable unprivileged user namespaces (sysctl kernel.unprivileged_userns_clone=1\n"+
			"and user.max_user_namespaces > 0) or run with CAP_SYS_ADMIN. Without this the\n"+
			"image smoke test cannot execute; it is not silently skipped so a broken CI\n"+
			"environment is visible.\n"+
			"bwrap probe output: %s (%v)", out, err)
	}

	// The probe lives inside the composed rootfs so it is present at the same
	// path under bwrap.
	ortProbe := `const path = "/config/opencode/plugins/opencode-magic-context";
const ort = require(path + "/node_modules/onnxruntime-node");
const model = path + "/models/Xenova/all-MiniLM-L6-v2/onnx/model_quantized.onnx";
(async () => {
  const session = await ort.InferenceSession.create(model, { intraOpNumThreads: 1 });
  console.log("ORT_OK inputs=" + session.inputNames.join(","));
})().catch((error) => {
  console.error("ORT_FAIL", error && error.message);
  process.exit(1);
});
`
	if err := os.WriteFile(filepath.Join(root, "ort_probe.cjs"), []byte(ortProbe), 0o644); err != nil {
		t.Fatalf("write ort probe: %v", err)
	}

	// P3 patch must be present so ORT honors the cgroup-derived thread cap.
	// The bundle may be nested (e.g. dist/v2/), so search recursively like the
	// original find(1).
	transformersPath, err := findTransformersBundle(filepath.Join(root, "config/opencode/plugins/opencode-magic-context/dist"))
	if err != nil {
		t.Fatalf("%v", err)
	}
	transformers, err := os.ReadFile(transformersPath)
	if err != nil {
		t.Fatalf("read transformers bundle %s: %v", transformersPath, err)
	}
	if !strings.Contains(string(transformers), "MAGIC_CONTEXT_INTRA_OP_THREADS") {
		t.Fatalf("plugin's transformers bundle is missing the intra-op thread cap patch (P3): %s", transformersPath)
	}

	// Feed the entrypoint a deterministic cgroup v2 quota (2 CPUs) and confirm
	// it exports the cap for the P3 patch. A fake cgroup tree keeps this
	// independent of the host's own limits.
	fakecg := t.TempDir()
	if err := os.WriteFile(filepath.Join(fakecg, "cpu.max"), []byte("200000 100000\n"), 0o644); err != nil {
		t.Fatalf("write fake cpu.max: %v", err)
	}
	threadsExpr := `console.log("THREADS=" + (process.env.MAGIC_CONTEXT_INTRA_OP_THREADS ?? "unset"))`
	threadsOut, threadsErr := runBwrap(t, root,
		"--tmpfs", "/sys", "--dir", "/sys/fs", "--ro-bind", fakecg, "/sys/fs/cgroup",
		"--setenv", "BUN_BE_BUN", "1",
		"/bin/entrypoint", "-e", threadsExpr)
	if !threadsRe.MatchString(threadsOut) {
		t.Fatalf("entrypoint did not export the cgroup-derived thread cap (err=%v): %s", threadsErr, threadsOut)
	}

	// The entrypoint seeds the /data model cache: a read-only symlink to the
	// bundled weights plus a ready pooling resolution record (no HF preflight).
	modelLink := filepath.Join(root, modelLinkRel)
	fi, err := os.Lstat(modelLink)
	if err != nil || fi.Mode()&os.ModeSymlink == 0 {
		t.Fatalf("entrypoint did not seed the /data model symlink at %s: %v", modelLink, err)
	}
	linkTarget, err := os.Readlink(modelLink)
	if err != nil || linkTarget != bundledModel {
		t.Fatalf("seeded /data model symlink does not resolve to bundled weights: %q (%v)", linkTarget, err)
	}
	bundledDir := filepath.Join(root, bundledModel)
	if di, err := os.Stat(bundledDir); err != nil || !di.IsDir() {
		t.Fatalf("bundled model directory %s is missing: %v", bundledDir, err)
	}

	resolutionPath := filepath.Join(root, "data/models/.pooling-metadata/6f1b7d474d1fe77ecfbaccaf01cd42866377ac26806b644145f80275276e1bdb/resolution.json")
	resolution, err := os.ReadFile(resolutionPath)
	if err != nil {
		t.Fatalf("read pooling resolution %s: %v", resolutionPath, err)
	}
	if !strings.Contains(string(resolution), `"status":"ready"`) || !strings.Contains(string(resolution), `"pooling":"mean"`) {
		t.Fatalf("entrypoint did not seed a ready pooling resolution at %s: %s", resolutionPath, resolution)
	}

	// N1: a *dangling* symlink left by an earlier/partial run must be repaired.
	// access() follows the link and reports ENOENT, so the old code called
	// symlink() and got EEXIST, leaving it dangling forever. Running the
	// entrypoint again also proves repair works when the resolution record
	// already exists.
	if err := os.Remove(modelLink); err != nil {
		t.Fatalf("remove seeded model symlink: %v", err)
	}
	if err := os.Symlink("/nonexistent/dangling-target", modelLink); err != nil {
		t.Fatalf("create dangling model symlink: %v", err)
	}
	if _, err := os.Stat(modelLink); err == nil {
		t.Fatalf("test setup: expected the pre-created model symlink to be dangling")
	}
	repairOut, repairErr := runBwrap(t, root,
		"--setenv", "BUN_BE_BUN", "1",
		"/bin/entrypoint", "-e", `console.log("REPAIR_OK")`)
	if repairErr != nil {
		t.Fatalf("entrypoint failed while repairing the dangling symlink: %s (%v)", repairOut, repairErr)
	}
	fi, err = os.Lstat(modelLink)
	if err != nil || fi.Mode()&os.ModeSymlink == 0 {
		t.Fatalf("entrypoint did not repair the pre-existing dangling model symlink: %v", err)
	}
	linkTarget, err = os.Readlink(modelLink)
	if err != nil || linkTarget != bundledModel {
		t.Fatalf("repaired model symlink does not point at bundled weights: %q (%v)", linkTarget, err)
	}
	if di, err := os.Stat(bundledDir); err != nil || !di.IsDir() {
		t.Fatalf("bundled model directory %s is missing after repair: %v", bundledDir, err)
	}

	versionOut, versionErr := runBwrap(t, root, "/bin/opencode", "--version")
	if !versionRe.MatchString(versionOut) {
		t.Fatalf("/bin/opencode --version did not report v2.4.5 (err=%v): %s", versionErr, versionOut)
	}

	direnvOut, direnvErr := runBwrap(t, root, "/bin/direnv", "version")
	if got := strings.TrimSpace(direnvOut); got != "2.37.1" {
		t.Fatalf("/bin/direnv version = %q, want 2.37.1 (err=%v)", got, direnvErr)
	}

	ortOut, ortErr := runBwrap(t, root,
		"--setenv", "BUN_BE_BUN", "1",
		"/bin/opencode", "/ort_probe.cjs")
	if !ortRe.MatchString(ortOut) {
		t.Fatalf("onnxruntime-node session did not load (err=%v): %s", ortErr, ortOut)
	}

	t.Logf("image smoke test passed: %s", versionRe.FindString(versionOut))
}

// findTransformersBundle returns the first dist/transformers.node-*.js bundle
// found under dist (recursively), mirroring the original find(1) -print -quit.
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

// resolveTestPath maps a runfiles-relative path to an absolute path using the
// Bazel test-runfiles environment, mirroring third_party/verifier.go. The
// process working directory is never consulted.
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

// bwrapBaseArgs are the sandbox bindings shared by every in-image command,
// mirroring the shell test's bwrap_args array.
func bwrapBaseArgs(root string) []string {
	return []string{
		"--bind", root, "/",
		"--dev", "/dev",
		"--proc", "/proc",
		"--tmpfs", "/tmp",
		"--setenv", "HOME", "/root",
		"--setenv", "MAGIC_CONTEXT_STORAGE_DIR", "/data",
		"--setenv", "ORT_DISABLE_TELEMETRY", "1",
		"--setenv", "XDG_CACHE_HOME", "/cache",
		"--setenv", "XDG_CONFIG_HOME", "/config",
		"--setenv", "XDG_DATA_HOME", "/data",
		"--setenv", "XDG_STATE_HOME", "/state",
		"--chdir", "/",
	}
}

// assertImageEnv reads the env declared in the OCI image config and checks the
// four XDG storage roots plus the plugin storage root. Reading the actual image
// config (rather than the test's own run environment) keeps the assertion tied
// to what the image ships.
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

// ociBlobPath maps a sha256:<hex> digest to its blob file inside an OCI image
// directory, rejecting anything that is not a plain sha256 digest.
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

func runBwrap(t *testing.T, root string, extra ...string) (string, error) {
	t.Helper()
	args := append(bwrapBaseArgs(root), extra...)
	out, err := exec.Command("bwrap", args...).CombinedOutput()
	return string(out), err
}

// extractLayer streams one tar layer into root. It sniffs the gzip magic bytes
// and never buffers a whole layer in memory. Entry names are validated against
// absolute paths and parent traversal; directory and file modes are preserved.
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
			// Metadata only; nothing to materialize.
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

// tarFileMode converts POSIX tar mode bits (including setuid/setgid/sticky)
// into a Go os.FileMode suitable for Chmod.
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
