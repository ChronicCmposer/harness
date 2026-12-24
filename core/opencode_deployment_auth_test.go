package main

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"syscall"
	"testing"
	"time"
)

const (
	deploymentStartupTimeout  = 45 * time.Second
	deploymentShutdownTimeout = 10 * time.Second
	deploymentRequestTimeout  = 15 * time.Second
	deploymentAuthUser        = "opencode"
	deploymentExpectedVersion = "2.6.7"
)

var deploymentListenPattern = regexp.MustCompile(`server listening on (http://[^\s]+)`)

type deploymentSyncBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *deploymentSyncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *deploymentSyncBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

type deploymentServer struct {
	cmd      *exec.Cmd
	stdout   *deploymentSyncBuffer
	stderr   *deploymentSyncBuffer
	done     chan struct{}
	mu       sync.Mutex
	waitErr  error
	stopOnce sync.Once
}

func deploymentImageRoot(t *testing.T) string {
	t.Helper()
	var args []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	if len(args) != 3 {
		t.Fatalf("expected three composed image layer tars, got %d: %v", len(args), args)
	}
	root := t.TempDir()
	for _, arg := range args {
		extractLayer(t, resolveTestPath(t, arg), root)
	}
	return root
}

func deploymentIsolatedRoot(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	for _, name := range []string{"home", "tmp", "config", "state", "data", "cache"} {
		if err := os.MkdirAll(filepath.Join(root, name), 0o755); err != nil {
			t.Fatalf("create isolated directory %s: %v", name, err)
		}
	}
	return root
}

func deploymentEnv(root string, extra map[string]string) []string {
	env := []string{
		"HOME=" + filepath.Join(root, "home"),
		"OPENCODE_TEST_HOME=" + filepath.Join(root, "home"),
		"XDG_CONFIG_HOME=" + filepath.Join(root, "config"),
		"XDG_STATE_HOME=" + filepath.Join(root, "state"),
		"XDG_DATA_HOME=" + filepath.Join(root, "data"),
		"XDG_CACHE_HOME=" + filepath.Join(root, "cache"),
		"TMPDIR=" + filepath.Join(root, "tmp"),
		"PATH=/nonexistent",
		"NO_COLOR=1",
		"BUN_DISABLE_TELEMETRY=1",
		"DO_NOT_TRACK=1",
		"OPENCODE_DISABLE_MODELS_FETCH=1",
	}
	for key, value := range extra {
		env = append(env, key+"="+value)
	}
	return env
}

func startDeploymentServer(t *testing.T, binary, workRoot string, extra map[string]string, extraArgs ...string) *deploymentServer {
	t.Helper()
	args := append([]string{"serve", "--hostname", "127.0.0.1", "--port", "0"}, extraArgs...)
	cmd := exec.Command(binary, args...)
	cmd.Dir = workRoot
	cmd.Env = deploymentEnv(workRoot, extra)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	stdout := &deploymentSyncBuffer{}
	stderr := &deploymentSyncBuffer{}
	cmd.Stdout = stdout
	cmd.Stderr = stderr
	if err := cmd.Start(); err != nil {
		t.Fatalf("start composed image opencode: %v", err)
	}
	process := &deploymentServer{
		cmd:    cmd,
		stdout: stdout,
		stderr: stderr,
		done:   make(chan struct{}),
	}
	go func() {
		err := cmd.Wait()
		process.mu.Lock()
		process.waitErr = err
		process.mu.Unlock()
		close(process.done)
	}()
	t.Cleanup(process.stop)
	return process
}

func (p *deploymentServer) alive() bool {
	select {
	case <-p.done:
		return false
	default:
		return true
	}
}

func (p *deploymentServer) exitError() error {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.waitErr
}

func (p *deploymentServer) stop() {
	p.stopOnce.Do(func() {
		if !p.alive() {
			return
		}
		pid := p.cmd.Process.Pid
		_ = syscall.Kill(-pid, syscall.SIGTERM)
		select {
		case <-p.done:
		case <-time.After(deploymentShutdownTimeout):
			_ = syscall.Kill(-pid, syscall.SIGKILL)
			<-p.done
		}
	})
}

func waitForDeploymentListening(t *testing.T, process *deploymentServer) string {
	t.Helper()
	deadline := time.Now().Add(deploymentStartupTimeout)
	for {
		if match := deploymentListenPattern.FindStringSubmatch(process.stdout.String()); match != nil {
			return match[1]
		}
		if !process.alive() {
			t.Fatalf(
				"server exited before listening (err=%v)\nstdout:\n%s\nstderr:\n%s",
				process.exitError(),
				process.stdout.String(),
				process.stderr.String(),
			)
		}
		if time.Now().After(deadline) {
			process.stop()
			t.Fatalf("server did not listen within %s\nstdout:\n%s\nstderr:\n%s", deploymentStartupTimeout, process.stdout.String(), process.stderr.String())
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func deploymentBasicAuthorization(username, password string) string {
	return "Basic " + base64.StdEncoding.EncodeToString([]byte(username+":"+password))
}

func deploymentInfoRequest(baseURL, authorization string) (int, string, error) {
	return deploymentInfoRequestWithHeaders(baseURL, authorization, nil)
}

func deploymentInfoRequestWithHeaders(baseURL, authorization string, headers map[string]string) (int, string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), deploymentRequestTimeout)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, baseURL+"/api/info", nil)
	if err != nil {
		return 0, "", err
	}
	if authorization != "" {
		request.Header.Set("Authorization", authorization)
	}
	for name, value := range headers {
		request.Header.Set(name, value)
	}
	client := &http.Client{Transport: &http.Transport{Proxy: nil, DisableKeepAlives: true}}
	response, err := client.Do(request)
	if err != nil {
		return 0, "", err
	}
	defer response.Body.Close()
	body, err := io.ReadAll(response.Body)
	if err != nil {
		return 0, "", err
	}
	return response.StatusCode, string(body), nil
}

func waitForDeploymentInfo(t *testing.T, baseURL, authorization string, process *deploymentServer) (int, string) {
	t.Helper()
	deadline := time.Now().Add(deploymentStartupTimeout)
	var lastErr error
	for {
		status, body, err := deploymentInfoRequest(baseURL, authorization)
		if err == nil {
			return status, body
		}
		lastErr = err
		if !process.alive() {
			t.Fatalf(
				"server exited before /api/info responded (err=%v, last request=%v)\nstdout:\n%s\nstderr:\n%s",
				process.exitError(),
				lastErr,
				process.stdout.String(),
				process.stderr.String(),
			)
		}
		if time.Now().After(deadline) {
			process.stop()
			t.Fatalf("/api/info did not respond within %s (last request=%v)\nstdout:\n%s\nstderr:\n%s", deploymentStartupTimeout, lastErr, process.stdout.String(), process.stderr.String())
		}
		time.Sleep(50 * time.Millisecond)
	}
}

func assertDeploymentInfoVersion(t *testing.T, body string) {
	t.Helper()
	var info struct {
		Version string `json:"version"`
	}
	if err := json.Unmarshal([]byte(body), &info); err != nil {
		t.Fatalf("decode /api/info body %q: %v", body, err)
	}
	if info.Version != deploymentExpectedVersion {
		t.Fatalf("/api/info version = %q, want %q", info.Version, deploymentExpectedVersion)
	}
}

func deploymentLogs(root string) string {
	var logs strings.Builder
	entries, err := os.ReadDir(filepath.Join(root, "data", "opencode", "log"))
	if err != nil {
		return ""
	}
	for _, entry := range entries {
		if entry.IsDir() {
			continue
		}
		data, err := os.ReadFile(filepath.Join(root, "data", "opencode", "log", entry.Name()))
		if err == nil {
			logs.Write(data)
		}
	}
	return logs.String()
}

func TestOpencodeImageDeploymentRequiresPassword(t *testing.T) {
	imageRoot := deploymentImageRoot(t)
	binary := filepath.Join(imageRoot, "bin", "opencode")
	if info, err := os.Stat(binary); err != nil || info.IsDir() {
		t.Fatalf("composed image binary %s is missing: %v", binary, err)
	}
	secret := "deployment-auth-test-password-7c1f9a"
	workRoot := deploymentIsolatedRoot(t)
	process := startDeploymentServer(t, binary, workRoot, map[string]string{
		"OPENCODE_PASSWORD": secret,
	}, "--cors", "https://code.cmposer.cc")
	baseURL := waitForDeploymentListening(t, process)
	status, body := waitForDeploymentInfo(t, baseURL, "", process)
	if status != http.StatusUnauthorized {
		t.Fatalf("unauthenticated /api/info status = %d, want 401; body=%s", status, body)
	}
	status, body = waitForDeploymentInfo(t, baseURL, deploymentBasicAuthorization(deploymentAuthUser, "wrong-password"), process)
	if status != http.StatusUnauthorized {
		t.Fatalf("wrong-password /api/info status = %d, want 401; body=%s", status, body)
	}
	status, body = waitForDeploymentInfo(t, baseURL, deploymentBasicAuthorization("wrong-user", secret), process)
	if status != http.StatusUnauthorized {
		t.Fatalf("wrong-user /api/info status = %d, want 401; body=%s", status, body)
	}
	status, body = waitForDeploymentInfo(t, baseURL, deploymentBasicAuthorization(deploymentAuthUser, secret), process)
	if status != http.StatusOK {
		t.Fatalf("valid-credentials /api/info status = %d, want 200; body=%s", status, body)
	}
	assertDeploymentInfoVersion(t, body)
	if strings.Contains(body, secret) {
		t.Fatalf("valid-credentials /api/info response leaked the configured password")
	}

	allowedHeaders := map[string]string{
		"Origin":          "https://code.cmposer.cc",
		"Sec-Fetch-Site":  "cross-site",
		"Sec-Fetch-Mode":  "cors",
		"Sec-Fetch-Dest":  "empty",
	}
	status, body, err := deploymentInfoRequestWithHeaders(baseURL, deploymentBasicAuthorization(deploymentAuthUser, secret), allowedHeaders)
	if err != nil || status != http.StatusOK {
		t.Fatalf("allowed-cors /api/info status = %d, want 200 (err=%v); body=%s", status, err, body)
	}
	assertDeploymentInfoVersion(t, body)

	allowedHeaders["Origin"] = "https://example.com"
	status, body, err = deploymentInfoRequestWithHeaders(baseURL, deploymentBasicAuthorization(deploymentAuthUser, secret), allowedHeaders)
	if err != nil || status != http.StatusForbidden || !strings.Contains(body, "Cross-site requests to the API are not allowed") {
		t.Fatalf("disallowed-cors /api/info status = %d, want 403 ForbiddenError (err=%v); body=%s", status, err, body)
	}

	navigationHeaders := map[string]string{
		"Origin":          "https://code.cmposer.cc",
		"Sec-Fetch-Site":  "cross-site",
		"Sec-Fetch-Mode":  "navigate",
		"Sec-Fetch-Dest":  "document",
	}
	status, body, err = deploymentInfoRequestWithHeaders(baseURL, deploymentBasicAuthorization(deploymentAuthUser, secret), navigationHeaders)
	if err != nil || status != http.StatusForbidden || !strings.Contains(body, "Cross-site requests to the API are not allowed") {
		t.Fatalf("navigation /api/info status = %d, want 403 ForbiddenError (err=%v); body=%s", status, err, body)
	}

	process.stop()
	if strings.Contains(process.stdout.String(), secret) || strings.Contains(process.stderr.String(), secret) || strings.Contains(deploymentLogs(workRoot), secret) {
		t.Fatalf("always-auth server leaked the configured password")
	}
	if strings.Contains(process.stdout.String(), "server password") || strings.Contains(process.stderr.String(), "server password") {
		t.Fatalf("environment password was printed\nstdout:\n%s\nstderr:\n%s", process.stdout.String(), process.stderr.String())
	}
}
