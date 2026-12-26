package main

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func resolveRunfile(t *testing.T, path string) string {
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

func copyFile(t *testing.T, src, dst string, mode os.FileMode) {
	t.Helper()
	data, err := os.ReadFile(src)
	if err != nil {
		t.Fatalf("read %s: %v", src, err)
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		t.Fatalf("mkdir for %s: %v", dst, err)
	}
	if err := os.WriteFile(dst, data, mode); err != nil {
		t.Fatalf("write %s: %v", dst, err)
	}
}

func TestBraveSearchMCPInitializeWithoutNodeOrNetwork(t *testing.T) {
	var inputs []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		inputs = append(inputs, arg)
	}
	if len(inputs) != 3 {
		t.Fatalf("expected bundle, pinned opencode, and bwrap wrapper paths, got %d: %v", len(inputs), inputs)
	}
	bundle := resolveRunfile(t, inputs[0])
	opencode := resolveRunfile(t, inputs[1])
	bwrap := resolveRunfile(t, inputs[2])

	if _, err := os.Stat(bwrap); err != nil {
		t.Fatalf("Bazel bwrap wrapper is missing at %s: %v", bwrap, err)
	}

	root := t.TempDir()
	for _, dir := range []string{"bin", "config/opencode/mcp/brave-search", "lib", "usr/lib", "tmp"} {
		if err := os.MkdirAll(filepath.Join(root, dir), 0o755); err != nil {
			t.Fatalf("mkdir /%s: %v", dir, err)
		}
	}
	copyFile(t, opencode, filepath.Join(root, "bin/opencode"), 0o755)
	copyFile(t, bundle, filepath.Join(root, "config/opencode/mcp/brave-search/index.js"), 0o644)

	if _, err := os.Stat(filepath.Join(root, "usr/bin/node")); err == nil {
		t.Fatalf("staged root unexpectedly contains /usr/bin/node")
	}

	request := `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"brave-runtime-test","version":"1.0"}}}` + "\n"
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, bwrap,
		"--unshare-user-try",
		"--bind", root, "/",
		"--dev", "/dev",
		"--proc", "/proc",
		"--ro-bind", "/lib", "/lib",
		"--ro-bind", "/usr/lib", "/usr/lib",
		"--tmpfs", "/tmp",
		"--unshare-net",
		"--clearenv",
		"--setenv", "BUN_BE_BUN", "1",
		"--setenv", "PATH", "/nonexistent",
		"--setenv", "BRAVE_API_KEY", "test",
		"--setenv", "HOME", "/tmp",
		"--chdir", "/",
		"/bin/opencode",
		"/config/opencode/mcp/brave-search/index.js",
	)
	cmd.Stdin = strings.NewReader(request)
	var stdout, stderr strings.Builder
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	if ctx.Err() == context.DeadlineExceeded {
		t.Fatalf("MCP initialize timed out (stdout=%q stderr=%q)", stdout.String(), stderr.String())
	}
	if err != nil {
		var exitErr *exec.ExitError
		if errors.As(err, &exitErr) {
			t.Fatalf("MCP initialize exited with %v: stdout=%q stderr=%q", err, stdout.String(), stderr.String())
		}
		t.Fatalf("run bwrap: %v (stdout=%q stderr=%q)", err, stdout.String(), stderr.String())
	}

	var response struct {
		JSONRPC string `json:"jsonrpc"`
		ID      int    `json:"id"`
		Result  struct {
			ProtocolVersion string `json:"protocolVersion"`
			ServerInfo      struct {
				Name    string `json:"name"`
				Version string `json:"version"`
			} `json:"serverInfo"`
		} `json:"result"`
		Error any `json:"error"`
	}
	found := false
	for _, line := range strings.Split(stdout.String(), "\n") {
		line = strings.TrimSpace(line)
		if !strings.HasPrefix(line, "{") {
			continue
		}
		if err := json.Unmarshal([]byte(line), &response); err == nil && response.ID == 1 {
			found = true
			break
		}
	}
	if !found {
		t.Fatalf("no JSON-RPC initialize response found: stdout=%q stderr=%q", stdout.String(), stderr.String())
	}
	if response.Error != nil {
		t.Fatalf("initialize returned JSON-RPC error %v: stderr=%q", response.Error, stderr.String())
	}
	if response.Result.ServerInfo.Name != "brave-search-mcp-server" {
		t.Fatalf("initialize serverInfo.name = %q, want brave-search-mcp-server", response.Result.ServerInfo.Name)
	}
	if response.Result.ServerInfo.Version != "2.2.0" {
		t.Fatalf("initialize serverInfo.version = %q, want 2.2.0", response.Result.ServerInfo.Version)
	}
}
