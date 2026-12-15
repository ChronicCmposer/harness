// Image-level smoke test for //core:opencode_image.
//
// This test composes the exact tar layers that make up the image into a
// scratch rootfs, then runs the image under bubblewrap (the same mechanism
// used to verify the image by hand). The image now ships only shared runtime
// layers; plugins and deployment config are mounted from the host at runtime
// and are covered by //core:opencode_mount_test.
//
// It checks, in order:
//
//  1. Layer extraction: the three layers (rootfs, CPython runtime, licenses)
//     are stream-extracted in image layer order, handling the gzip rootfs and
//     raw tars, preserving directories, regular files, symlinks, hardlinks,
//     and their modes (0555/0644/0755/01777).
//  2. Storage roots and env: /data, /state, /cache, /config exist mode 0755,
//     and the OCI image config declares XDG_DATA_HOME=/data,
//     XDG_STATE_HOME=/state, XDG_CACHE_HOME=/cache, XDG_CONFIG_HOME=/config.
//  3. No baked plugins/config: no /config/opencode/plugins payload, no
//     /config/direnv/direnv.toml, no /config/cortexkit/magic-context.jsonc,
//     and no /opt/deepseek-tokenizer.
//  4. bwrap preflight: bubblewrap must be installed and able to create a
//     sandbox; otherwise the realistic host cause is reported (fail fast).
//  5. cgroup thread cap: with a fake cpu.max of "200000 100000" the entrypoint
//     exports MAGIC_CONTEXT_INTRA_OP_THREADS=2 (THREADS=2).
//  6. Seeded model symlink: /data/models/Xenova/all-MiniLM-L6-v2 is a symlink
//     to the mounted-plugin model path.
//  7. Pooling resolution: the seeded resolution.json records "status":"ready"
//     and "pooling":"mean".
//  8. Dangling repair: an intentionally dangling pre-existing model symlink is
//     repaired by re-running the entrypoint.
//  9. Version: /bin/opencode --version reports opencode v2.4.5.
//  10. Direnv: /bin/direnv version reports 2.37.1.
//  11. CPython: /opt/cpython/bin/python3.15 reports Python 3.15.
//
// bwrap needs user namespaces and mount privileges, which the Bazel sandbox
// can deny, so this target is tagged no-sandbox/local and gated to
// linux/aarch64.
package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

var (
	threadsRe = regexp.MustCompile(`(?m)^THREADS=2$`)
	versionRe = regexp.MustCompile(`opencode v2\.4\.5`)
	pythonRe  = regexp.MustCompile(`Python 3\.15`)
)

func TestOpencodeImage(t *testing.T) {
	// Bazel passes the three layer tars (from BUILD args) plus the OCI image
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
	if len(imageArgs) != 4 {
		t.Fatalf("expected three layer tars in image order (rootfs, CPython runtime, licenses) plus the OCI image directory, got %d: %v", len(imageArgs), imageArgs)
	}

	layers := make([]string, 3)
	for i, arg := range imageArgs[:3] {
		layers[i] = resolveTestPath(t, arg)
	}
	imageDir := resolveTestPath(t, imageArgs[3])

	root := t.TempDir()
	for _, layer := range layers {
		extractLayer(t, layer, root)
	}

	// The four XDG storage roots must exist in the composed image, writable by
	// the root runtime user so OpenCode and mounted plugins can create their own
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

	// Plugins and deployment config are staged on the host and mounted at
	// runtime; none of that payload may be baked into the image.
	for _, path := range []string{
		"config/opencode/plugins/opencode-magic-context",
		"config/opencode/plugins/current-time.ts",
		"config/opencode/plugins/direnv.ts",
		"config/opencode/plugins/no-bash-contract.ts",
		"config/opencode/plugins/count_deepseek_tokens.ts",
		"config/direnv/direnv.toml",
		"config/cortexkit/magic-context.jsonc",
		"opt/deepseek-tokenizer",
	} {
		if _, err := os.Stat(filepath.Join(root, path)); err == nil {
			t.Fatalf("baked plugin/config payload /%s is present in the image, want it removed", path)
		}
	}

	if _, err := os.Stat(filepath.Join(root, "opt/cpython/bin/python3.15")); err != nil {
		t.Fatalf("CPython runtime /opt/cpython/bin/python3.15 is missing from the image: %v", err)
	}

	direnvInfo, err := os.Stat(filepath.Join(root, "bin/direnv"))
	if err != nil {
		t.Fatalf("bin/direnv is missing from the composed image: %v", err)
	}
	if perm := direnvInfo.Mode().Perm(); perm != 0o555 {
		t.Fatalf("bin/direnv has mode %04o, want 0555", perm)
	}

	assertImageEnv(t, imageDir)

	// bwrap must exist before anything can run under it.
	if _, err := exec.LookPath("bwrap"); err != nil {
		t.Fatalf("opencode_image_test: required tool `bwrap` (bubblewrap) is not installed.\n" +
			"This test composes the real image layers and runs /bin/opencode and\n" +
			"/bin/entrypoint inside bubblewrap. Install bubblewrap (Debian/Ubuntu:\n" +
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
	// mounted plugin weights plus a ready pooling resolution record.
	modelLink := filepath.Join(root, modelLinkRel)
	fi, err := os.Lstat(modelLink)
	if err != nil || fi.Mode()&os.ModeSymlink == 0 {
		t.Fatalf("entrypoint did not seed the /data model symlink at %s: %v", modelLink, err)
	}
	linkTarget, err := os.Readlink(modelLink)
	if err != nil || linkTarget != bundledModel {
		t.Fatalf("seeded /data model symlink does not resolve to the mounted plugin path: %q (%v)", linkTarget, err)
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
	// Running the entrypoint again also proves repair works when the resolution
	// record already exists.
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
		t.Fatalf("repaired model symlink does not point at the mounted plugin path: %q (%v)", linkTarget, err)
	}

	versionOut, versionErr := runBwrap(t, root, "/bin/opencode", "--version")
	if !versionRe.MatchString(versionOut) {
		t.Fatalf("/bin/opencode --version did not report v2.4.5 (err=%v): %s", versionErr, versionOut)
	}

	direnvOut, direnvErr := runBwrap(t, root, "/bin/direnv", "version")
	if got := strings.TrimSpace(direnvOut); got != "2.37.1" {
		t.Fatalf("/bin/direnv version = %q, want 2.37.1 (err=%v)", got, direnvErr)
	}

	pythonOut, pythonErr := runBwrap(t, root, "/opt/cpython/bin/python3.15", "--version")
	if !pythonRe.MatchString(pythonOut) {
		t.Fatalf("/opt/cpython/bin/python3.15 --version did not report Python 3.15 (err=%v): %s", pythonErr, pythonOut)
	}

	t.Logf("image smoke test passed: %s", versionRe.FindString(versionOut))
}
