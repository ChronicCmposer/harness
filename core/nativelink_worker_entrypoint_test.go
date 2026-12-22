package main

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func testArgs(argv []string) []string {
	var args []string
	for _, arg := range argv {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	return args
}

func resolveEntrypointTestPath(t *testing.T, path string) string {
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

func parseNice(t *testing.T, output string) int {
	t.Helper()
	for _, line := range strings.Split(strings.TrimSpace(output), "\n") {
		idx := strings.LastIndex(line, ") ")
		if idx < 0 {
			continue
		}
		fields := strings.Fields(line[idx+2:])
		if len(fields) < 17 {
			continue
		}
		var nice int
		if _, err := fmt.Sscanf(fields[16], "%d", &nice); err != nil {
			t.Fatalf("parse nice field from /proc/self/stat %q: %v", line, err)
		}
		return nice
	}
	t.Fatalf("no /proc/self/stat line found in output: %q", output)
	return 0
}

func TestNativelinkWorkerEntrypointAppliesNice(t *testing.T) {
	args := testArgs(os.Args[1:])
	if len(args) != 1 {
		t.Fatalf("expected the nativelink worker entrypoint path, got %d: %v", len(args), args)
	}
	entrypoint := resolveEntrypointTestPath(t, args[0])

	for _, command := range []string{
		"cat /proc/self/stat",
		"/bin/sh -c 'cat /proc/self/stat'",
	} {
		output, err := exec.Command(entrypoint, "/bin/sh", "-c", command).CombinedOutput()
		if err != nil {
			t.Fatalf("entrypoint command %q failed (err=%v): %s", command, err, output)
		}
		if nice := parseNice(t, string(output)); nice != 10 {
			t.Fatalf("entrypoint command %q nice = %d, want 10", command, nice)
		}
	}
}
