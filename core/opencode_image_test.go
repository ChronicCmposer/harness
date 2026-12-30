package main

import (
	"debug/elf"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

var (
	threadsRe = regexp.MustCompile(`(?m)^THREADS=2$`)
)

func TestOpencodeImage(t *testing.T) {
	var imageArgs []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		imageArgs = append(imageArgs, arg)
	}
	if len(imageArgs) != 5 {
		t.Fatalf("expected three layer tars in image order (rootfs, CPython runtime, licenses), the OCI image directory, and the bwrap wrapper, got %d: %v", len(imageArgs), imageArgs)
	}

	layers := make([]string, 3)
	for i, arg := range imageArgs[:3] {
		layers[i] = resolveTestPath(t, arg)
	}
	imageDir := resolveTestPath(t, imageArgs[3])
	bwrap := resolveTestPath(t, imageArgs[4])

	opencodePin := readPin(t, "opencode")
	direnvPin := readPin(t, "direnv")
	browsePin := readPin(t, "browse")
	ghPin := readPin(t, "gh")
	cpythonPin := readPin(t, "cpython")
	ytdlpPin := readPin(t, "yt-dlp")
	bunPin := readPin(t, "bun")
	pythonBinary := pinBinary(cpythonPin)
	if !strings.HasPrefix(pythonBinary, "python") {
		t.Fatalf("cpython pin binary %q is not named python<tag>", pythonBinary)
	}
	pythonTag := strings.TrimPrefix(pythonBinary, "python")
	pythonSitePackages := "/usr/lib/python" + pythonTag + "/site-packages"
	pythonSitePackagesRel := strings.TrimPrefix(pythonSitePackages, "/")
	bunVersionParts := strings.SplitN(bunPin.Version, ".", 2)
	if len(bunVersionParts) != 2 {
		t.Fatalf("bun pin version %q is not dotted", bunPin.Version)
	}
	bunMajor := bunVersionParts[0] + "."

	root := t.TempDir()
	for _, layer := range layers {
		extractLayer(t, layer, root)
	}

	for _, dir := range []string{"data", "state", "cache", "config"} {
		info, err := os.Stat(filepath.Join(root, dir))
		if err != nil || !info.IsDir() {
			t.Fatalf("image storage root /%s is missing or not a directory: %v", dir, err)
		}
		if perm := info.Mode().Perm(); perm != 0o755 {
			t.Fatalf("image storage root /%s has mode %04o, want 0755", dir, perm)
		}
	}
	if info, err := os.Stat(filepath.Join(root, "root/dev")); err != nil || !info.IsDir() {
		t.Fatalf("image mountpoint /root/dev is missing or not a directory: %v", err)
	}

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

	if _, err := os.Stat(filepath.Join(root, "usr/bin", pythonBinary)); err != nil {
		t.Fatalf("CPython runtime /usr/bin/%s is missing from the image: %v", pythonBinary, err)
	}
	pythonLink := filepath.Join(root, "usr/bin/python3")
	linkInfo, err := os.Lstat(pythonLink)
	if err != nil || linkInfo.Mode()&os.ModeSymlink == 0 {
		t.Fatalf("/usr/bin/python3 must be a symlink: %v (mode=%v)", err, linkInfo.Mode())
	}
	pythonLinkTarget, err := os.Readlink(pythonLink)
	if err != nil || pythonLinkTarget != "/usr/bin/"+pythonBinary {
		t.Fatalf("/usr/bin/python3 symlink target = %q, want /usr/bin/%s (%v)", pythonLinkTarget, pythonBinary, err)
	}
	if _, err := os.Stat(filepath.Join(root, "usr/bin/yt-dlp")); err != nil {
		t.Fatalf("/usr/bin/yt-dlp is missing from the image: %v", err)
	}
	if _, err := os.Stat(filepath.Join(root, pythonSitePackagesRel, "yt_dlp", "__init__.py")); err != nil {
		t.Fatalf("pinned yt_dlp package is missing from %s: %v", pythonSitePackages, err)
	}
	for _, nodePath := range []string{"bin/node", "usr/bin/node"} {
		if _, err := os.Stat(filepath.Join(root, nodePath)); err == nil {
			t.Fatalf("image contains Node binary /%s, want no Node dependency", nodePath)
		}
	}

	direnvInfo, err := os.Stat(filepath.Join(root, "bin/direnv"))
	if err != nil {
		t.Fatalf("bin/direnv is missing from the composed image: %v", err)
	}
	if perm := direnvInfo.Mode().Perm(); perm != 0o555 {
		t.Fatalf("bin/direnv has mode %04o, want 0555", perm)
	}

	browseInfo, err := os.Stat(filepath.Join(root, "bin/browse"))
	if err != nil {
		t.Fatalf("bin/browse is missing from the composed image: %v", err)
	}
	if perm := browseInfo.Mode().Perm(); perm != 0o555 {
		t.Fatalf("bin/browse has mode %04o, want 0555", perm)
	}

	libzPath := filepath.Join(root, "lib/aarch64-linux-gnu/libz.so.1")
	libzInfo, err := os.Stat(libzPath)
	if err != nil {
		t.Fatalf("/lib/aarch64-linux-gnu/libz.so.1 is missing from the composed image: %v", err)
	}
	if perm := libzInfo.Mode().Perm(); perm != 0o555 {
		t.Fatalf("/lib/aarch64-linux-gnu/libz.so.1 has mode %04o, want 0555", perm)
	}
	libzFile, err := elf.Open(libzPath)
	if err != nil {
		t.Fatalf("open /lib/aarch64-linux-gnu/libz.so.1 as ELF: %v", err)
	}
	sonames, err := libzFile.DynString(elf.DT_SONAME)
	libzFile.Close()
	if err != nil || len(sonames) != 1 || sonames[0] != "libz.so.1" {
		t.Fatalf("/lib/aarch64-linux-gnu/libz.so.1 SONAME = %v (err=%v), want libz.so.1", sonames, err)
	}

	localeArchive, err := os.Stat(filepath.Join(root, "usr/lib/locale/locale-archive"))
	if err != nil {
		t.Fatalf("/usr/lib/locale/locale-archive is missing from the composed image: %v", err)
	}
	if perm := localeArchive.Mode().Perm(); perm != 0o644 {
		t.Fatalf("/usr/lib/locale/locale-archive has mode %04o, want 0644", perm)
	}
	if localeArchive.Size() == 0 {
		t.Fatalf("/usr/lib/locale/locale-archive is empty")
	}

	assertImageEnv(t, imageDir)

	if _, err := os.Stat(bwrap); err != nil {
		t.Fatalf("opencode_image_test: Bazel bwrap wrapper is missing at %s: %v", bwrap, err)
	}

	if out, err := exec.Command(bwrap, "--unshare-user-try", "--dev-bind", "/", "/", "true").CombinedOutput(); err != nil {
		t.Fatalf("opencode_image_test: bubblewrap cannot create a sandbox on this host.\n"+
			"Enable unprivileged user namespaces (sysctl kernel.unprivileged_userns_clone=1\n"+
			"and user.max_user_namespaces > 0) or run with CAP_SYS_ADMIN. Without this the\n"+
			"image smoke test cannot execute; it is not silently skipped so a broken CI\n"+
			"environment is visible.\n"+
			"bwrap probe output: %s (%v)", out, err)
	}

	fakecg := t.TempDir()
	if err := os.WriteFile(filepath.Join(fakecg, "cpu.max"), []byte("200000 100000\n"), 0o644); err != nil {
		t.Fatalf("write fake cpu.max: %v", err)
	}
	threadsExpr := `console.log("THREADS=" + (process.env.MAGIC_CONTEXT_INTRA_OP_THREADS ?? "unset"))`
	threadsOut, threadsErr := runBwrap(t, bwrap, root,
		"--tmpfs", "/sys", "--dir", "/sys/fs", "--ro-bind", fakecg, "/sys/fs/cgroup",
		"--setenv", "BUN_BE_BUN", "1",
		"/bin/entrypoint", "-e", threadsExpr)
	if !threadsRe.MatchString(threadsOut) {
		t.Fatalf("entrypoint did not export the cgroup-derived thread cap (err=%v): %s", threadsErr, threadsOut)
	}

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

	if err := os.Remove(modelLink); err != nil {
		t.Fatalf("remove seeded model symlink: %v", err)
	}
	if err := os.Symlink("/nonexistent/dangling-target", modelLink); err != nil {
		t.Fatalf("create dangling model symlink: %v", err)
	}
	if _, err := os.Stat(modelLink); err == nil {
		t.Fatalf("test setup: expected the pre-created model symlink to be dangling")
	}
	repairOut, repairErr := runBwrap(t, bwrap, root,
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

	versionOut, versionErr := runBwrap(t, bwrap, root, "/bin/opencode", "--version")
	if !strings.Contains(versionOut, "opencode v"+opencodePin.Version) {
		t.Fatalf("/bin/opencode --version did not report opencode v%s (err=%v): %s", opencodePin.Version, versionErr, versionOut)
	}

	direnvOut, direnvErr := runBwrap(t, bwrap, root, "/bin/direnv", "version")
	if got := strings.TrimSpace(direnvOut); got != direnvPin.Version {
		t.Fatalf("/bin/direnv version = %q, want %s (err=%v)", got, direnvPin.Version, direnvErr)
	}

	browseOut, browseErr := runBwrap(t, bwrap, root, "/bin/browse", "--version")
	if got := strings.TrimSpace(browseOut); got != browsePin.Version {
		t.Fatalf("/bin/browse --version = %q, want %s (err=%v)", got, browsePin.Version, browseErr)
	}

	ghOut, ghErr := runBwrap(t, bwrap, root, "/bin/gh", "--version")
	if !strings.Contains(ghOut, "gh version "+ghPin.Version+" (") {
		t.Fatalf("/bin/gh --version did not report gh version %s (err=%v): %s", ghPin.Version, ghErr, ghOut)
	}
	if err := os.MkdirAll(filepath.Join(root, "config", "gh"), 0o755); err != nil {
		t.Fatalf("create test /config/gh directory: %v", err)
	}
	if err := os.WriteFile(filepath.Join(root, "config", "gh", "config.yml"), []byte("editor: test-editor\n"), 0o644); err != nil {
		t.Fatalf("write test /config/gh/config.yml: %v", err)
	}
	ghConfigOut, ghConfigErr := runBwrap(t, bwrap, root, "/bin/gh", "config", "get", "editor")
	if got := strings.TrimSpace(ghConfigOut); got != "test-editor" {
		t.Fatalf("/bin/gh config get editor = %q, want test-editor (err=%v)", got, ghConfigErr)
	}

	pythonOut, pythonErr := runBwrap(t, bwrap, root, "/usr/bin/"+pythonBinary, "--version")
	if !strings.Contains(pythonOut, "Python "+pythonTag) {
		t.Fatalf("/usr/bin/%s --version did not report Python %s (err=%v): %s", pythonBinary, pythonTag, pythonErr, pythonOut)
	}

	imagePath := "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
	python3Out, python3Err := runBwrap(t, bwrap, root, "/usr/bin/python3", "--version")
	if !strings.Contains(python3Out, "Python "+pythonTag) {
		t.Fatalf("/usr/bin/python3 did not resolve to Python %s (err=%v): %s", pythonTag, python3Err, python3Out)
	}

	purelibOut, purelibErr := runBwrap(t, bwrap, root,
		"--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/python3", "-c", `import sysconfig; print(sysconfig.get_path("purelib"))`)
	if got := strings.TrimSpace(purelibOut); got != pythonSitePackages {
		t.Fatalf("/usr/bin/python3 purelib = %q, want %s (err=%v)", got, pythonSitePackages, purelibErr)
	}

	importOut, importErr := runBwrap(t, bwrap, root,
		"--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/python3", "-c", `import yt_dlp; print(yt_dlp.__file__)`)
	if got := strings.TrimSpace(importOut); got != pythonSitePackages+"/yt_dlp/__init__.py" {
		t.Fatalf("yt_dlp import path = %q, want %s/yt_dlp/__init__.py (err=%v)", got, pythonSitePackages, importErr)
	}

	ytdlpVersionOut, ytdlpVersionErr := runBwrap(t, bwrap, root,
		"--setenv", "PATH", imagePath,
		"--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/yt-dlp", "--version")
	if got := strings.TrimSpace(ytdlpVersionOut); got != ytdlpPin.Version {
		t.Fatalf("/usr/bin/yt-dlp --version = %q, want %s (err=%v)", got, ytdlpPin.Version, ytdlpVersionErr)
	}

	ytdlpHelpOut, ytdlpHelpErr := runBwrap(t, bwrap, root,
		"--setenv", "PATH", imagePath,
		"--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/yt-dlp", "--help")
	if ytdlpHelpErr != nil {
		t.Fatalf("/usr/bin/yt-dlp --help failed: %s (%v)", ytdlpHelpOut, ytdlpHelpErr)
	}
	ytdlpHelpFlat := strings.Join(strings.Fields(ytdlpHelpOut), " ")
	if !strings.Contains(ytdlpHelpFlat, "JavaScript runtime") || !strings.Contains(ytdlpHelpFlat, "deno, node, quickjs, bun") {
		t.Fatalf("/usr/bin/yt-dlp --help does not list bun as a JavaScript runtime: %s", ytdlpHelpOut)
	}

	bunWhichOut, bunWhichErr := runBwrap(t, bwrap, root,
		"--setenv", "PATH", imagePath,
		"/usr/bin/python3", "-c", `import shutil; print(shutil.which("bun") or "NONE")`)
	if got := strings.TrimSpace(bunWhichOut); got != "/bin/bun" {
		t.Fatalf("bun is not discoverable on the image PATH: %q (err=%v)", got, bunWhichErr)
	}

	bunRuntimeOut, bunRuntimeErr := runBwrap(t, bwrap, root,
		"--setenv", "PATH", imagePath,
		"--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/python3", "-c", `from yt_dlp.utils._jsruntime import BunJsRuntime; info = BunJsRuntime().info; print("NONE" if info is None else f"{info.name} {info.version} {info.supported}")`)
	if got := strings.TrimSpace(bunRuntimeOut); !strings.HasPrefix(got, "bun "+bunMajor) || !strings.HasSuffix(got, " True") {
		t.Fatalf("yt-dlp did not discover bun as a supported JavaScript runtime: %q (err=%v)", got, bunRuntimeErr)
	}

	nodeWhichOut, nodeWhichErr := runBwrap(t, bwrap, root,
		"--setenv", "PATH", imagePath,
		"/usr/bin/python3", "-c", `import shutil; print(shutil.which("node") or "NONE")`)
	if got := strings.TrimSpace(nodeWhichOut); got != "NONE" {
		t.Fatalf("image PATH unexpectedly resolves node: %q (err=%v)", got, nodeWhichErr)
	}

	t.Logf("image smoke test passed: %s", strings.TrimSpace(versionOut))
}
