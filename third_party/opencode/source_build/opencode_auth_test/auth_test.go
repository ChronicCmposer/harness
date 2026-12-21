package main

import (
	"bytes"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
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
	startupTimeout  = 45 * time.Second
	shutdownTimeout = 10 * time.Second
	requestTimeout  = 15 * time.Second
	authUser        = "opencode"
	expectedVersion = "2.6.6"
)

var (
	listenPattern   = regexp.MustCompile(`server listening on (http://[^\s]+)`)
	passwordPattern = regexp.MustCompile(`server password (\S+)`)
)

type syncBuffer struct {
	mu  sync.Mutex
	buf bytes.Buffer
}

func (b *syncBuffer) Write(p []byte) (int, error) {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.Write(p)
}

func (b *syncBuffer) String() string {
	b.mu.Lock()
	defer b.mu.Unlock()
	return b.buf.String()
}

type serverProcess struct {
	cmd      *exec.Cmd
	stdout   *syncBuffer
	stderr   *syncBuffer
	done     chan struct{}
	mu       sync.Mutex
	waitErr  error
	stopOnce sync.Once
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

func sourceBinaryPath(t *testing.T) string {
	t.Helper()
	args := []string{}
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	if len(args) != 1 {
		t.Fatalf("expected one source-built binary path argument, got %d: %v", len(args), args)
	}
	return resolveTestPath(t, args[0])
}

func isolatedRoot(t *testing.T) string {
	t.Helper()
	root := t.TempDir()
	for _, name := range []string{"home", "tmp", "config", "state", "data", "cache"} {
		if err := os.MkdirAll(filepath.Join(root, name), 0o755); err != nil {
			t.Fatalf("create isolated directory %s: %v", name, err)
		}
	}
	return root
}

func isolatedEnv(root string, extra map[string]string) []string {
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

func startServerProcess(t *testing.T, binary, root string, extra map[string]string, args ...string) *serverProcess {
	t.Helper()
	cmd := exec.Command(binary, args...)
	cmd.Dir = root
	cmd.Env = isolatedEnv(root, extra)
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true}
	stdout := &syncBuffer{}
	stderr := &syncBuffer{}
	cmd.Stdout = stdout
	cmd.Stderr = stderr
	if err := cmd.Start(); err != nil {
		t.Fatalf("start source-built opencode %v: %v", args, err)
	}
	process := &serverProcess{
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

func (p *serverProcess) alive() bool {
	select {
	case <-p.done:
		return false
	default:
		return true
	}
}

func (p *serverProcess) exitError() error {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.waitErr
}

func (p *serverProcess) stop() {
	p.stopOnce.Do(func() {
		if !p.alive() {
			return
		}
		pid := p.cmd.Process.Pid
		_ = syscall.Kill(-pid, syscall.SIGTERM)
		select {
		case <-p.done:
		case <-time.After(shutdownTimeout):
			_ = syscall.Kill(-pid, syscall.SIGKILL)
			<-p.done
		}
	})
}

func waitForListening(t *testing.T, process *serverProcess) string {
	t.Helper()
	deadline := time.Now().Add(startupTimeout)
	for {
		if match := listenPattern.FindStringSubmatch(process.stdout.String()); match != nil {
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
			t.Fatalf("server did not listen within %s\nstdout:\n%s\nstderr:\n%s", startupTimeout, process.stdout.String(), process.stderr.String())
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func waitForPrintedPassword(t *testing.T, process *serverProcess) string {
	t.Helper()
	deadline := time.Now().Add(startupTimeout)
	for {
		if match := passwordPattern.FindStringSubmatch(process.stdout.String()); match != nil {
			return match[1]
		}
		if !process.alive() {
			t.Fatalf(
				"server exited before printing password (err=%v)\nstdout:\n%s\nstderr:\n%s",
				process.exitError(),
				process.stdout.String(),
				process.stderr.String(),
			)
		}
		if time.Now().After(deadline) {
			process.stop()
			t.Fatalf("server did not print password within %s\nstdout:\n%s\nstderr:\n%s", startupTimeout, process.stdout.String(), process.stderr.String())
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func runServerExpectExit(t *testing.T, binary, root string, extra map[string]string, args ...string) (int, string, string) {
	t.Helper()
	cmd := exec.Command(binary, args...)
	cmd.Dir = root
	cmd.Env = isolatedEnv(root, extra)
	stdout := &syncBuffer{}
	stderr := &syncBuffer{}
	cmd.Stdout = stdout
	cmd.Stderr = stderr
	if err := cmd.Start(); err != nil {
		t.Fatalf("start source-built opencode %v: %v", args, err)
	}
	done := make(chan error, 1)
	go func() {
		done <- cmd.Wait()
	}()
	select {
	case err := <-done:
		code := 0
		if err != nil {
			exitErr, ok := err.(*exec.ExitError)
			if !ok {
				t.Fatalf("wait source-built opencode %v: %v", args, err)
			}
			code = exitErr.ExitCode()
		}
		return code, stdout.String(), stderr.String()
	case <-time.After(startupTimeout):
		_ = cmd.Process.Kill()
		<-done
		t.Fatalf("process did not exit within %s\nstdout:\n%s\nstderr:\n%s", startupTimeout, stdout.String(), stderr.String())
		return 0, "", ""
	}
}

func basicAuthorization(username, password string) string {
	return "Basic " + base64.StdEncoding.EncodeToString([]byte(username+":"+password))
}

func testClient() *http.Client {
	return &http.Client{Transport: &http.Transport{Proxy: nil}}
}

func infoResponse(t *testing.T, baseURL, authorization string) (int, string) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), requestTimeout)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, baseURL+"/api/info", nil)
	if err != nil {
		t.Fatalf("create /api/info request: %v", err)
	}
	if authorization != "" {
		request.Header.Set("Authorization", authorization)
	}
	response, err := testClient().Do(request)
	if err != nil {
		t.Fatalf("GET /api/info: %v", err)
	}
	defer response.Body.Close()
	body, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatalf("read /api/info body: %v", err)
	}
	if response.StatusCode == http.StatusOK {
		var decoded struct {
			Version string `json:"version"`
		}
		if err := json.Unmarshal(body, &decoded); err != nil {
			t.Fatalf("decode /api/info body %q: %v", string(body), err)
		}
		if decoded.Version != expectedVersion {
			t.Fatalf("/api/info version = %q, expected %q", decoded.Version, expectedVersion)
		}
	}
	return response.StatusCode, string(body)
}

func pathResponse(t *testing.T, baseURL, path, authorization string) int {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), requestTimeout)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, baseURL+path, nil)
	if err != nil {
		t.Fatalf("create %s request: %v", path, err)
	}
	if authorization != "" {
		request.Header.Set("Authorization", authorization)
	}
	response, err := testClient().Do(request)
	if err != nil {
		t.Fatalf("GET %s: %v", path, err)
	}
	defer response.Body.Close()
	_, _ = io.Copy(io.Discard, response.Body)
	return response.StatusCode
}

func eventStreamResponse(t *testing.T, baseURL, authorization string) (int, string) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), requestTimeout)
	defer cancel()
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, baseURL+"/api/event", nil)
	if err != nil {
		t.Fatalf("create /api/event request: %v", err)
	}
	if authorization != "" {
		request.Header.Set("Authorization", authorization)
	}
	response, err := testClient().Do(request)
	if err != nil {
		t.Fatalf("GET /api/event: %v", err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		_, _ = io.Copy(io.Discard, response.Body)
		return response.StatusCode, ""
	}
	buffer := make([]byte, 4096)
	var collected strings.Builder
	for {
		count, readErr := response.Body.Read(buffer)
		if count > 0 {
			collected.Write(buffer[:count])
			if strings.Contains(collected.String(), "server.connected") {
				return response.StatusCode, collected.String()
			}
		}
		if readErr != nil {
			return response.StatusCode, collected.String()
		}
	}
}

func pairingSession(t *testing.T, baseURL, authorization string) (int, string) {
	t.Helper()
	ctx, cancel := context.WithTimeout(context.Background(), requestTimeout)
	defer cancel()
	pairRequest, err := http.NewRequestWithContext(ctx, http.MethodPost, baseURL+"/api/pair", nil)
	if err != nil {
		t.Fatalf("create /api/pair request: %v", err)
	}
	if authorization != "" {
		pairRequest.Header.Set("Authorization", authorization)
	}
	pairResponse, err := testClient().Do(pairRequest)
	if err != nil {
		t.Fatalf("POST /api/pair: %v", err)
	}
	pairBody, err := io.ReadAll(pairResponse.Body)
	pairResponse.Body.Close()
	if err != nil {
		t.Fatalf("read /api/pair body: %v", err)
	}
	if pairResponse.StatusCode != http.StatusOK {
		return pairResponse.StatusCode, ""
	}
	var pairingCode struct {
		Code string `json:"code"`
	}
	if err := json.Unmarshal(pairBody, &pairingCode); err != nil {
		t.Fatalf("decode /api/pair body %q: %v", string(pairBody), err)
	}
	if pairingCode.Code == "" {
		t.Fatalf("/api/pair returned empty code: %s", string(pairBody))
	}
	connectCtx, connectCancel := context.WithTimeout(context.Background(), requestTimeout)
	defer connectCancel()
	connectRequest, err := http.NewRequestWithContext(connectCtx, http.MethodGet, baseURL+"/auth/connect/"+url.PathEscape(pairingCode.Code), nil)
	if err != nil {
		t.Fatalf("create pairing connect request: %v", err)
	}
	connectRequest.Header.Set("Accept", "application/json")
	connectResponse, err := testClient().Do(connectRequest)
	if err != nil {
		t.Fatalf("GET /auth/connect: %v", err)
	}
	defer connectResponse.Body.Close()
	connectBody, err := io.ReadAll(connectResponse.Body)
	if err != nil {
		t.Fatalf("read /auth/connect body: %v", err)
	}
	if connectResponse.StatusCode != http.StatusOK {
		return connectResponse.StatusCode, ""
	}
	var session struct {
		Token string `json:"token"`
	}
	if err := json.Unmarshal(connectBody, &session); err != nil {
		t.Fatalf("decode /auth/connect body %q: %v", string(connectBody), err)
	}
	return connectResponse.StatusCode, session.Token
}

func readJSONObject(t *testing.T, path string) map[string]any {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", path, err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(data, &decoded); err != nil {
		t.Fatalf("decode %s: %v", path, err)
	}
	return decoded
}

func waitForRegistration(t *testing.T, process *serverProcess, path string) map[string]any {
	t.Helper()
	deadline := time.Now().Add(startupTimeout)
	for {
		data, err := os.ReadFile(path)
		if err == nil {
			var decoded map[string]any
			if json.Unmarshal(data, &decoded) == nil && decoded["url"] != nil {
				return decoded
			}
		}
		if !process.alive() {
			t.Fatalf(
				"server exited before registering service (err=%v)\nstdout:\n%s\nstderr:\n%s",
				process.exitError(),
				process.stdout.String(),
				process.stderr.String(),
			)
		}
		if time.Now().After(deadline) {
			process.stop()
			t.Fatalf("service registration %s did not appear within %s", path, startupTimeout)
		}
		time.Sleep(20 * time.Millisecond)
	}
}

func readLogs(root string) string {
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

func assertAbsent(t *testing.T, label, text, secret string) {
	t.Helper()
	if secret != "" && strings.Contains(text, secret) {
		t.Fatalf("%s leaked secret %q", label, secret)
	}
}

func assertAuthenticationDisabled(t *testing.T, baseURL string, process *serverProcess) {
	t.Helper()
	if status, body := infoResponse(t, baseURL, ""); status != http.StatusOK {
		t.Fatalf("unauthenticated /api/info status = %d, expected 200; body=%s", status, body)
	}
	if status, _ := infoResponse(t, baseURL, basicAuthorization(authUser, "wrong-password")); status != http.StatusOK {
		t.Fatalf("authenticated /api/info status = %d, expected 200 when auth is disabled", status)
	}
	if status, event := eventStreamResponse(t, baseURL, ""); status != http.StatusOK || !strings.Contains(event, "server.connected") {
		t.Fatalf("unauthenticated /api/event status=%d event=%q, expected 200 server.connected", status, event)
	}
	if status := pathResponse(t, baseURL, "/api/unauthenticated-route-check", ""); status == http.StatusUnauthorized {
		t.Fatalf("unauthenticated unknown route returned 401 when auth is disabled")
	}
	if status, token := pairingSession(t, baseURL, ""); status != http.StatusOK || token != "" {
		t.Fatalf("disabled pairing connect status=%d token=%q, expected 200 empty token", status, token)
	}
	if strings.Contains(process.stdout.String(), "server password") || strings.Contains(process.stderr.String(), "server password") {
		t.Fatalf("disabled auth printed a server password\nstdout:\n%s\nstderr:\n%s", process.stdout.String(), process.stderr.String())
	}
}

func TestAuthDisabledByEnvironmentAllowsUnauthenticatedAccess(t *testing.T) {
	binary := sourceBinaryPath(t)
	root := isolatedRoot(t)
	process := startServerProcess(t, binary, root, map[string]string{"OPENCODE_AUTH": "false"}, "serve", "--hostname", "127.0.0.1", "--port", "0")
	baseURL := waitForListening(t, process)
	assertAuthenticationDisabled(t, baseURL, process)
}

func TestNoAuthFlagDisablesAuthenticationAndIgnoresPassword(t *testing.T) {
	binary := sourceBinaryPath(t)
	secret := "dummy-no-auth-secret-7f3c9a"
	cases := []struct {
		name string
		env  map[string]string
	}{
		{name: "no environment", env: map[string]string{}},
		{name: "dummy password and auth enabled environment", env: map[string]string{
			"OPENCODE_AUTH":     "true",
			"OPENCODE_PASSWORD": secret,
		}},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			root := isolatedRoot(t)
			process := startServerProcess(t, binary, root, testCase.env, "serve", "--no-auth", "--hostname", "127.0.0.1", "--port", "0")
			baseURL := waitForListening(t, process)
			assertAuthenticationDisabled(t, baseURL, process)
			assertAbsent(t, "stdout", process.stdout.String(), secret)
			assertAbsent(t, "stderr", process.stderr.String(), secret)
			assertAbsent(t, "logs", readLogs(root), secret)
		})
	}
}

func TestInvalidAuthEnvironmentFailsLoudly(t *testing.T) {
	binary := sourceBinaryPath(t)
	cases := []struct {
		name string
		args []string
	}{
		{name: "default", args: []string{"serve", "--hostname", "127.0.0.1", "--port", "0"}},
		{name: "no auth flag", args: []string{"serve", "--no-auth", "--hostname", "127.0.0.1", "--port", "0"}},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			root := isolatedRoot(t)
			code, stdout, stderr := runServerExpectExit(t, binary, root, map[string]string{"OPENCODE_AUTH": "not-a-boolean"}, testCase.args...)
			if code == 0 {
				t.Fatalf("invalid OPENCODE_AUTH exited 0\nstdout:\n%s\nstderr:\n%s", stdout, stderr)
			}
			if !strings.Contains(stdout+stderr, "OPENCODE_AUTH") {
				t.Fatalf("invalid OPENCODE_AUTH error did not name OPENCODE_AUTH\nstdout:\n%s\nstderr:\n%s", stdout, stderr)
			}
		})
	}
}

func TestAuthEnabledDefaultRequiresGeneratedPassword(t *testing.T) {
	binary := sourceBinaryPath(t)
	cases := []struct {
		name string
		env  map[string]string
	}{
		{name: "unset password", env: map[string]string{}},
		{name: "empty password environment", env: map[string]string{"OPENCODE_PASSWORD": ""}},
		{name: "explicit auth enabled", env: map[string]string{"OPENCODE_AUTH": "true"}},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			root := isolatedRoot(t)
			process := startServerProcess(t, binary, root, testCase.env, "serve", "--hostname", "127.0.0.1", "--port", "0")
			baseURL := waitForListening(t, process)
			password := waitForPrintedPassword(t, process)
			if status, _ := infoResponse(t, baseURL, ""); status != http.StatusUnauthorized {
				t.Fatalf("unauthenticated /api/info status = %d, expected 401", status)
			}
			if status, _ := infoResponse(t, baseURL, basicAuthorization(authUser, "wrong-password")); status != http.StatusUnauthorized {
				t.Fatalf("wrong password /api/info status = %d, expected 401", status)
			}
			if status, _ := infoResponse(t, baseURL, basicAuthorization("wrong-user", password)); status != http.StatusUnauthorized {
				t.Fatalf("wrong username /api/info status = %d, expected 401", status)
			}
			if status, body := infoResponse(t, baseURL, basicAuthorization(authUser, password)); status != http.StatusOK {
				t.Fatalf("valid credentials /api/info status = %d, expected 200; body=%s", status, body)
			}
			sessionStatus, sessionToken := pairingSession(t, baseURL, basicAuthorization(authUser, password))
			if sessionStatus != http.StatusOK || sessionToken == "" {
				t.Fatalf("enabled pairing connect status=%d token=%q, expected 200 non-empty token", sessionStatus, sessionToken)
			}
			if status, body := infoResponse(t, baseURL, basicAuthorization(authUser, sessionToken)); status != http.StatusOK {
				t.Fatalf("pairing session token /api/info status = %d, expected 200; body=%s", status, body)
			}
			if status, _ := eventStreamResponse(t, baseURL, ""); status != http.StatusUnauthorized {
				t.Fatalf("unauthenticated /api/event status = %d, expected 401", status)
			}
			if status, event := eventStreamResponse(t, baseURL, basicAuthorization(authUser, password)); status != http.StatusOK || !strings.Contains(event, "server.connected") {
				t.Fatalf("authenticated /api/event status=%d event=%q, expected 200 server.connected", status, event)
			}
			if status := pathResponse(t, baseURL, "/api/route-auth-check", ""); status != http.StatusUnauthorized {
				t.Fatalf("unauthenticated route status = %d, expected 401", status)
			}
		})
	}
}

func TestAuthEnabledWithEnvironmentPasswordRequiresBasicCredentials(t *testing.T) {
	binary := sourceBinaryPath(t)
	secret := "environment-password-4b8e2d"
	cases := []struct {
		name string
		env  map[string]string
	}{
		{name: "OPENCODE_PASSWORD", env: map[string]string{"OPENCODE_PASSWORD": secret}},
		{name: "explicit auth enabled", env: map[string]string{"OPENCODE_AUTH": "true", "OPENCODE_PASSWORD": secret}},
		{name: "legacy OPENCODE_SERVER_PASSWORD", env: map[string]string{"OPENCODE_SERVER_PASSWORD": secret}},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			root := isolatedRoot(t)
			process := startServerProcess(t, binary, root, testCase.env, "serve", "--hostname", "127.0.0.1", "--port", "0")
			baseURL := waitForListening(t, process)
			if strings.Contains(process.stdout.String(), "server password") || strings.Contains(process.stderr.String(), "server password") {
				t.Fatalf("environment password was printed\nstdout:\n%s\nstderr:\n%s", process.stdout.String(), process.stderr.String())
			}
			assertAbsent(t, "stdout", process.stdout.String(), secret)
			assertAbsent(t, "stderr", process.stderr.String(), secret)
			if status, _ := infoResponse(t, baseURL, ""); status != http.StatusUnauthorized {
				t.Fatalf("unauthenticated /api/info status = %d, expected 401", status)
			}
			if status, _ := infoResponse(t, baseURL, basicAuthorization(authUser, "wrong-password")); status != http.StatusUnauthorized {
				t.Fatalf("wrong password /api/info status = %d, expected 401", status)
			}
			if status, _ := infoResponse(t, baseURL, basicAuthorization("wrong-user", secret)); status != http.StatusUnauthorized {
				t.Fatalf("wrong username /api/info status = %d, expected 401", status)
			}
			if status, body := infoResponse(t, baseURL, basicAuthorization(authUser, secret)); status != http.StatusOK {
				t.Fatalf("valid credentials /api/info status = %d, expected 200; body=%s", status, body)
			}
			if status, _ := eventStreamResponse(t, baseURL, ""); status != http.StatusUnauthorized {
				t.Fatalf("unauthenticated /api/event status = %d, expected 401", status)
			}
			if status, event := eventStreamResponse(t, baseURL, basicAuthorization(authUser, secret)); status != http.StatusOK || !strings.Contains(event, "server.connected") {
				t.Fatalf("authenticated /api/event status=%d event=%q, expected 200 server.connected", status, event)
			}
			if status := pathResponse(t, baseURL, "/api/route-auth-check", ""); status != http.StatusUnauthorized {
				t.Fatalf("unauthenticated route status = %d, expected 401", status)
			}
			process.stop()
			assertAbsent(t, "logs", readLogs(root), secret)
		})
	}
}

func TestServiceRegistrationOmitsPasswordWhenAuthDisabled(t *testing.T) {
	binary := sourceBinaryPath(t)
	secret := "service-secret-c1d7e3"
	cases := []struct {
		name       string
		env        map[string]string
		extraArgs  []string
		staleConfig bool
	}{
		{name: "disabled by environment", env: map[string]string{
			"OPENCODE_AUTH":     "false",
			"OPENCODE_PASSWORD": secret,
		}},
		{name: "disabled by flag and dummy password", env: map[string]string{
			"OPENCODE_PASSWORD": secret,
		}, extraArgs: []string{"--no-auth"}},
		{name: "disabled with stale config password", env: map[string]string{
			"OPENCODE_AUTH": "false",
		}, staleConfig: true},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			root := isolatedRoot(t)
			configPath := filepath.Join(root, "config", "opencode", "service.json")
			if testCase.staleConfig {
				if err := os.MkdirAll(filepath.Dir(configPath), 0o755); err != nil {
					t.Fatalf("create service config directory: %v", err)
				}
				if err := os.WriteFile(configPath, []byte(fmt.Sprintf("{\"password\":%q}\n", secret)), 0o600); err != nil {
					t.Fatalf("write stale service config: %v", err)
				}
			}
			args := append([]string{"serve"}, testCase.extraArgs...)
			args = append(args, "--service", "--hostname", "127.0.0.1", "--port", "0")
			process := startServerProcess(t, binary, root, testCase.env, args...)
			baseURL := waitForListening(t, process)
			registration := waitForRegistration(t, process, filepath.Join(root, "state", "opencode", "service.json"))
			if _, found := registration["password"]; found {
				t.Fatalf("disabled service registration included password field: %v", registration)
			}
			if registeredURL, _ := registration["url"].(string); registeredURL != baseURL {
				t.Fatalf("registration url = %q, expected listening url %q", registeredURL, baseURL)
			}
			if status, body := infoResponse(t, baseURL, ""); status != http.StatusOK {
				t.Fatalf("disabled service unauthenticated /api/info status = %d, expected 200; body=%s", status, body)
			}
			if status, _ := infoResponse(t, baseURL, basicAuthorization(authUser, secret)); status != http.StatusOK {
				t.Fatalf("disabled service supplied-password /api/info status = %d, expected 200", status)
			}
			if strings.Contains(process.stdout.String(), "server password") || strings.Contains(process.stderr.String(), "server password") {
				t.Fatalf("disabled service printed a server password\nstdout:\n%s\nstderr:\n%s", process.stdout.String(), process.stderr.String())
			}
			assertAbsent(t, "stdout", process.stdout.String(), secret)
			assertAbsent(t, "stderr", process.stderr.String(), secret)
			assertAbsent(t, "logs", readLogs(root), secret)
			if !testCase.staleConfig {
				if _, err := os.Stat(configPath); err == nil {
					data, readErr := os.ReadFile(configPath)
					if readErr != nil {
						t.Fatalf("read service config: %v", readErr)
					}
					if strings.Contains(string(data), "password") {
						t.Fatalf("disabled service wrote password to config: %s", string(data))
					}
				}
			}
		})
	}
}

func TestServiceRegistrationPreservesPasswordWhenAuthEnabled(t *testing.T) {
	binary := sourceBinaryPath(t)
	root := isolatedRoot(t)
	process := startServerProcess(t, binary, root, map[string]string{"OPENCODE_AUTH": "true"}, "serve", "--service", "--hostname", "127.0.0.1", "--port", "0")
	baseURL := waitForListening(t, process)
	registration := waitForRegistration(t, process, filepath.Join(root, "state", "opencode", "service.json"))
	password, ok := registration["password"].(string)
	if !ok || password == "" {
		t.Fatalf("enabled service registration missing non-empty password: %v", registration)
	}
	config := readJSONObject(t, filepath.Join(root, "config", "opencode", "service.json"))
	configPassword, _ := config["password"].(string)
	if configPassword != password {
		t.Fatalf("enabled service config password does not match registration password")
	}
	if strings.Contains(process.stdout.String(), password) || strings.Contains(process.stderr.String(), password) {
		t.Fatalf("enabled service printed its password\nstdout:\n%s\nstderr:\n%s", process.stdout.String(), process.stderr.String())
	}
	if status, _ := infoResponse(t, baseURL, ""); status != http.StatusUnauthorized {
		t.Fatalf("enabled service unauthenticated /api/info status = %d, expected 401", status)
	}
	if status, _ := infoResponse(t, baseURL, basicAuthorization(authUser, "wrong-password")); status != http.StatusUnauthorized {
		t.Fatalf("enabled service wrong password /api/info status = %d, expected 401", status)
	}
	if status, body := infoResponse(t, baseURL, basicAuthorization(authUser, password)); status != http.StatusOK {
		t.Fatalf("enabled service authenticated /api/info status = %d, expected 200; body=%s", status, body)
	}
	if status, event := eventStreamResponse(t, baseURL, basicAuthorization(authUser, password)); status != http.StatusOK || !strings.Contains(event, "server.connected") {
		t.Fatalf("enabled service authenticated /api/event status=%d event=%q, expected 200 server.connected", status, event)
	}
	assertAbsent(t, "logs", readLogs(root), password)
}
