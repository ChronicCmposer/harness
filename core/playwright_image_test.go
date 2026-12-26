// Image-level smoke test for //core:playwright_image.
//
// The test composes the exact layered tarballs that make up the image into a
// scratch rootfs, checks the image contents and declared environment, and then
// runs the image under bubblewrap to prove that Bun (with no Node present)
// can import Playwright from the image path and launch the pinned
// chromium-headless-shell for a real page-content check.
//
// bwrap needs user namespaces and mount privileges, which the Bazel sandbox
// can deny, so this target is tagged no-sandbox/local and gated to
// linux/aarch64.
package main

import (
	"bufio"
	"io"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"syscall"
	"testing"
	"time"
)

var (
	playwrightBunVersionRe = regexp.MustCompile(`(?m)^BUN=1\.\d+\.\d+`)
	playwrightImagePath    = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
	playwrightBrowserPath  = "/opt/playwright/browsers"
)

func playwrightBwrapArgs(root string) []string {
	return []string{
		"--unshare-user-try",
		"--bind", root, "/",
		"--dev", "/dev",
		"--proc", "/proc",
		"--tmpfs", "/tmp",
		"--clearenv",
		"--setenv", "HOME", "/root",
		"--setenv", "PATH", playwrightImagePath,
		"--setenv", "PLAYWRIGHT_BROWSERS_PATH", playwrightBrowserPath,
		"--setenv", "XDG_CACHE_HOME", "/cache",
		"--setenv", "XDG_CONFIG_HOME", "/config",
		"--setenv", "XDG_DATA_HOME", "/data",
		"--setenv", "XDG_STATE_HOME", "/state",
		"--chdir", "/",
	}
}

func runPlaywrightBwrap(t *testing.T, bwrap, root string, extra ...string) (string, error) {
	t.Helper()
	args := append(playwrightBwrapArgs(root), extra...)
	out, err := exec.Command(bwrap, args...).CombinedOutput()
	return string(out), err
}

func assertPlaywrightImageConfig(t *testing.T, imageDir string) {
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
			Env        []string `json:"Env"`
			Entrypoint []string `json:"Entrypoint"`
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
		"HOME":                     "/root",
		"PATH":                     playwrightImagePath,
		"PLAYWRIGHT_BROWSERS_PATH": playwrightBrowserPath,
		"XDG_CACHE_HOME":           "/cache",
		"XDG_CONFIG_HOME":          "/config",
		"XDG_DATA_HOME":            "/data",
		"XDG_STATE_HOME":           "/state",
	}
	for key, value := range want {
		if got := env[key]; got != value {
			t.Fatalf("image env %s = %q, want %q (full env: %v)", key, got, value, imageConfig.Config.Env)
		}
	}

	entrypoint := strings.Join(imageConfig.Config.Entrypoint, " ")
	if !strings.Contains(entrypoint, "/bin/bun") ||
		!strings.Contains(entrypoint, "/opt/playwright/node_modules/playwright/cli.js") ||
		!strings.Contains(entrypoint, "run-server") {
		t.Fatalf("image entrypoint = %q, want the Bun Playwright run-server command", entrypoint)
	}
}

func TestPlaywrightImage(t *testing.T) {
	var imageArgs []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		imageArgs = append(imageArgs, arg)
	}
	if len(imageArgs) != 4 {
		t.Fatalf("expected two layer tars (playwright rootfs, licenses), the OCI image directory, and the bwrap wrapper, got %d: %v", len(imageArgs), imageArgs)
	}

	layers := make([]string, 2)
	for i, arg := range imageArgs[:2] {
		layers[i] = resolveTestPath(t, arg)
	}
	imageDir := resolveTestPath(t, imageArgs[2])
	bwrap := resolveTestPath(t, imageArgs[3])

	root := t.TempDir()
	for _, layer := range layers {
		extractLayer(t, layer, root)
	}

	assertPlaywrightImageConfig(t, imageDir)

	for _, dir := range []string{"tmp", "root", "cache", "config", "data", "state"} {
		info, err := os.Stat(filepath.Join(root, dir))
		if err != nil || !info.IsDir() {
			t.Fatalf("image storage root /%s is missing or not a directory: %v", dir, err)
		}
	}

	for _, path := range []string{
		"bin/bun",
		"bin/opencode",
		"bin/bash",
		"bin/busybox",
		"etc/passwd",
		"etc/group",
		"etc/nsswitch.conf",
		"etc/ssl/certs/ca-certificates.crt",
		"lib/ld-linux-aarch64.so.1",
		"lib/aarch64-linux-gnu/ld-linux-aarch64.so.1",
		"lib/aarch64-linux-gnu/libc.so.6",
		"usr/lib/aarch64-linux-gnu/libstdc++.so.6",
		"usr/lib/aarch64-linux-gnu/libX11.so.6",
		"usr/lib/aarch64-linux-gnu/libnss3.so",
		"usr/lib/aarch64-linux-gnu/libgbm.so.1",
		"opt/playwright/node_modules/playwright/cli.js",
		"opt/playwright/node_modules/playwright/index.mjs",
		"opt/playwright/node_modules/playwright-core/package.json",
		"opt/playwright/browsers/chromium_headless_shell-1255/INSTALLATION_COMPLETE",
		"opt/playwright/browsers/chromium_headless_shell-1255/chrome-headless-shell-linux-arm64/chrome-headless-shell",
		"opt/playwright/browsers/chromium_headless_shell-1255/chrome-headless-shell-linux-arm64/icudtl.dat",
		"opt/playwright/browsers/chromium_headless_shell-1255/chrome-headless-shell-linux-arm64/LICENSE.headless_shell",
		"usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
		"opt/playwright/licenses/playwright/LICENSE",
		"opt/playwright/licenses/browser/THIRD_PARTY_NOTICES",
		"THIRD_PARTY_LICENSES/MIT.txt",
	} {
		if _, err := os.Stat(filepath.Join(root, path)); err != nil {
			t.Fatalf("image is missing /%s: %v", path, err)
		}
	}

	for _, nodePath := range []string{"bin/node", "usr/bin/node", "usr/local/bin/node"} {
		if _, err := os.Stat(filepath.Join(root, nodePath)); err == nil {
			t.Fatalf("image contains Node binary /%s, want no Node dependency", nodePath)
		}
	}
	for _, hostCachePath := range []string{
		"root/.cache/ms-playwright",
		"home/opencode/.cache/ms-playwright",
		"opt/playwright/browsers/chromium-1255",
	} {
		if _, err := os.Stat(filepath.Join(root, hostCachePath)); err == nil {
			t.Fatalf("image contains unexpected path /%s", hostCachePath)
		}
	}

	browserBinary := filepath.Join(root, "opt/playwright/browsers/chromium_headless_shell-1255/chrome-headless-shell-linux-arm64/chrome-headless-shell")
	browserInfo, err := os.Stat(browserBinary)
	if err != nil {
		t.Fatalf("stat headless shell: %v", err)
	}
	if perm := browserInfo.Mode().Perm(); perm != 0o755 {
		t.Fatalf("headless shell mode = %04o, want 0755", perm)
	}
	if browserInfo.Size() < 100*1024*1024 {
		t.Fatalf("headless shell is unexpectedly small (%d bytes); likely not the real binary", browserInfo.Size())
	}

	if _, err := os.Stat(bwrap); err != nil {
		t.Fatalf("playwright_image_test: Bazel bwrap wrapper is missing at %s: %v", bwrap, err)
	}
	if out, err := exec.Command(bwrap, "--unshare-user-try", "--dev-bind", "/", "/", "true").CombinedOutput(); err != nil {
		t.Fatalf("playwright_image_test: bubblewrap cannot create a sandbox on this host: %s (%v)", out, err)
	}

	bunOut, bunErr := runPlaywrightBwrap(t, bwrap, root, "/bin/bun", "--version")
	if !strings.HasPrefix(strings.TrimSpace(bunOut), "1.") {
		t.Fatalf("/bin/bun --version did not report Bun 1.x (err=%v): %s", bunErr, bunOut)
	}

	bunRuntimeOut, bunRuntimeErr := runPlaywrightBwrap(t, bwrap, root,
		"/bin/bun", "-e", `console.log("BUN=" + process.versions.bun)`)
	if !playwrightBunVersionRe.MatchString(bunRuntimeOut) {
		t.Fatalf("/bin/bun did not run in Bun mode without caller-supplied BUN_BE_BUN (err=%v): %s", bunRuntimeErr, bunRuntimeOut)
	}

	nodeOut, nodeErr := runPlaywrightBwrap(t, bwrap, root,
		"/bin/bash", "-c", `command -v node || echo NONE`)
	if got := strings.TrimSpace(nodeOut); got != "NONE" {
		t.Fatalf("image PATH resolves node to %q (err=%v), want NONE", got, nodeErr)
	}

	launchScript := strings.Join([]string{
		`const { chromium } = await import("/opt/playwright/node_modules/playwright/index.mjs");`,
		`const browser = await chromium.launch({ headless: true });`,
		`const page = await browser.newPage();`,
		`await page.setContent("<html><body><h1 id=\"t\">playwright-ok</h1></body></html>");`,
		`console.log("CONTENT=" + await page.textContent("#t"));`,
		`console.log("BROWSER=" + browser.version());`,
		`await browser.close();`,
	}, "\n")
	launchOut, launchErr := runPlaywrightBwrap(t, bwrap, root, "/bin/bun", "-e", launchScript)
	if launchErr != nil {
		t.Fatalf("headless Chromium launch failed (err=%v): %s", launchErr, launchOut)
	}
	if !strings.Contains(launchOut, "CONTENT=playwright-ok") {
		t.Fatalf("headless Chromium page content check failed: %s", launchOut)
	}
	if !strings.Contains(launchOut, "BROWSER=159.0.8154.6") {
		t.Fatalf("headless Chromium reported an unexpected version: %s", launchOut)
	}

	probeListener, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatalf("allocate free port: %v", err)
	}
	port := probeListener.Addr().(*net.TCPAddr).Port
	probeListener.Close()

	serverArgs := append(playwrightBwrapArgs(root),
		"/bin/bun",
		"/opt/playwright/node_modules/playwright/cli.js",
		"run-server",
		"--host", "127.0.0.1",
		"--port", strconv.Itoa(port),
		"--path", "/",
	)
	server := exec.Command(bwrap, serverArgs...)
	server.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	stdout, err := server.StdoutPipe()
	if err != nil {
		t.Fatalf("server stdout pipe: %v", err)
	}
	var serverOutput strings.Builder
	var serverStderr strings.Builder
	server.Stderr = &serverStderr
	if err := server.Start(); err != nil {
		t.Fatalf("start run-server under bwrap: %v", err)
	}
	cleanup := func() {
		_ = syscall.Kill(-server.Process.Pid, syscall.SIGKILL)
		_ = server.Wait()
	}
	defer cleanup()

	listening := make(chan bool, 1)
	go func() {
		scanner := bufio.NewScanner(stdout)
		found := false
		for scanner.Scan() {
			line := scanner.Text()
			serverOutput.WriteString(line + "\n")
			if strings.Contains(line, "Listening on ws://127.0.0.1:"+strconv.Itoa(port)+"/") {
				found = true
				listening <- true
				return
			}
		}
		listening <- found
	}()

	select {
	case ok := <-listening:
		if !ok {
			t.Fatalf("run-server did not report a listening endpoint: %s%s", serverOutput.String(), serverStderr.String())
		}
	case <-time.After(20 * time.Second):
		t.Fatalf("timed out waiting for run-server to listen: %s%s", serverOutput.String(), serverStderr.String())
	}

	client := &http.Client{Timeout: 5 * time.Second}
	response, err := client.Get("http://127.0.0.1:" + strconv.Itoa(port) + "/")
	if err != nil {
		t.Fatalf("GET run-server HTTP endpoint: %v", err)
	}
	body, _ := io.ReadAll(response.Body)
	response.Body.Close()
	if response.StatusCode != http.StatusOK || !strings.Contains(string(body), "Running") {
		t.Fatalf("run-server endpoint status=%d body=%q, want 200 with Running", response.StatusCode, string(body))
	}

	t.Logf("playwright image smoke test passed: %s", strings.TrimSpace(bunOut))
}
