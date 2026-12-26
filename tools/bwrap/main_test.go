package main

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeFakeExecutable(t *testing.T, path, body string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(body), 0o755); err != nil {
		t.Fatal(err)
	}
}

func noExecutable() (string, error) {
	return "", os.ErrNotExist
}

func writeFakeRepo(t *testing.T, root, body string) string {
	t.Helper()
	binary := filepath.Join(root, "usr", "bin", "bwrap")
	writeFakeExecutable(t, binary, body)
	for _, dir := range []string{"lib/aarch64-linux-gnu", "usr/lib/aarch64-linux-gnu"} {
		if err := os.MkdirAll(filepath.Join(root, filepath.FromSlash(dir)), 0o755); err != nil {
			t.Fatal(err)
		}
	}
	return binary
}

func TestResolveRepoRootFromRunfilesDir(t *testing.T) {
	root := t.TempDir()
	repo := filepath.Join(root, "bubblewrap+")
	writeFakeRepo(t, repo, "#!/bin/sh\nexit 0\n")
	getenv := func(key string) string {
		if key == "RUNFILES_DIR" {
			return root
		}
		return ""
	}
	resolved, err := resolveRepoRoot(getenv, noExecutable)
	if err != nil {
		t.Fatalf("resolveRepoRoot() error = %v", err)
	}
	if resolved != repo {
		t.Fatalf("resolveRepoRoot() = %q, want %q", resolved, repo)
	}
}

func TestResolveRepoRootFromManifest(t *testing.T) {
	root := t.TempDir()
	repo := filepath.Join(root, "external", "bubblewrap+")
	writeFakeRepo(t, repo, "#!/bin/sh\nexit 0\n")
	manifest := filepath.Join(root, "runfiles.manifest")
	content := "bubblewrap+/usr/bin/bwrap " + filepath.Join(repo, "usr/bin/bwrap") + "\n"
	if err := os.WriteFile(manifest, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	getenv := func(key string) string {
		if key == "RUNFILES_MANIFEST_FILE" {
			return manifest
		}
		return ""
	}
	resolved, err := resolveRepoRoot(getenv, noExecutable)
	if err != nil {
		t.Fatalf("resolveRepoRoot() error = %v", err)
	}
	if resolved != repo {
		t.Fatalf("resolveRepoRoot() = %q, want %q", resolved, repo)
	}
}

func TestResolveRepoRootFromExecutable(t *testing.T) {
	root := t.TempDir()
	repo := filepath.Join(root, "bubblewrap+")
	writeFakeRepo(t, repo, "#!/bin/sh\nexit 0\n")
	executable := func() (string, error) {
		return filepath.Join(root, "_main", "tools", "bwrap", "bwrap"), nil
	}
	resolved, err := resolveRepoRoot(func(string) string { return "" }, executable)
	if err != nil {
		t.Fatalf("resolveRepoRoot() error = %v", err)
	}
	if resolved != repo {
		t.Fatalf("resolveRepoRoot() = %q, want %q", resolved, repo)
	}
}

func TestResolveRepoRootFromExecutableRunfilesDir(t *testing.T) {
	root := t.TempDir()
	binary := filepath.Join(root, "tools", "bwrap", "bwrap_", "bwrap")
	repo := binary + ".runfiles/+bubblewrap+bubblewrap"
	writeFakeRepo(t, repo, "#!/bin/sh\nexit 0\n")
	executable := func() (string, error) { return binary, nil }
	resolved, err := resolveRepoRoot(func(string) string { return "" }, executable)
	if err != nil {
		t.Fatalf("resolveRepoRoot() error = %v", err)
	}
	if resolved != repo {
		t.Fatalf("resolveRepoRoot() = %q, want %q", resolved, repo)
	}
}

func TestBuildEnvPrependsLibraryDirs(t *testing.T) {
	got := buildEnv([]string{"HOME=/root", "LD_LIBRARY_PATH=/existing/lib"}, []string{"/repo/lib", "/repo/usr/lib"})
	joined := strings.Join(got, "\n")
	if !strings.Contains(joined, "HOME=/root") {
		t.Fatalf("buildEnv dropped unrelated env entries: %v", got)
	}
	want := "LD_LIBRARY_PATH=/repo/lib:/repo/usr/lib:/existing/lib"
	if !strings.Contains(joined, want) {
		t.Fatalf("buildEnv() = %v, want entry %q", got, want)
	}
	for _, entry := range got {
		if entry == "LD_LIBRARY_PATH=/existing/lib" {
			t.Fatalf("buildEnv kept the duplicate existing LD_LIBRARY_PATH: %v", got)
		}
	}
}

func TestRunForwardsArgsAndEnvironment(t *testing.T) {
	root := t.TempDir()
	repo := filepath.Join(root, "bubblewrap+")
	script := "#!/bin/sh\nprintf 'LIB=%s\\n' \"$LD_LIBRARY_PATH\"\nfor arg in \"$@\"; do printf 'ARG=%s\\n' \"$arg\"; done\ncat\n"
	writeFakeRepo(t, repo, script)
	getenv := func(key string) string {
		if key == "RUNFILES_DIR" {
			return root
		}
		return ""
	}
	var stdout, stderr bytes.Buffer
	code := run([]string{"--dev-bind", "/", "/", "true"}, getenv, noExecutable, []string{"HOME=/root"}, strings.NewReader("input\n"), &stdout, &stderr)
	if code != 0 {
		t.Fatalf("run() code = %d, stderr = %q", code, stderr.String())
	}
	out := stdout.String()
	for _, want := range []string{
		"LIB=" + filepath.Join(repo, "lib/aarch64-linux-gnu") + ":" + filepath.Join(repo, "usr/lib/aarch64-linux-gnu"),
		"ARG=--dev-bind\nARG=/\nARG=/\nARG=true\n",
		"input\n",
	} {
		if !strings.Contains(out, want) {
			t.Fatalf("run() stdout = %q, want substring %q", out, want)
		}
	}
}

func TestRunPropagatesExitCode(t *testing.T) {
	root := t.TempDir()
	repo := filepath.Join(root, "bubblewrap+")
	writeFakeRepo(t, repo, "#!/bin/sh\nexit 7\n")
	getenv := func(key string) string {
		if key == "RUNFILES_DIR" {
			return root
		}
		return ""
	}
	var stdout, stderr bytes.Buffer
	code := run([]string{"true"}, getenv, noExecutable, nil, strings.NewReader(""), &stdout, &stderr)
	if code != 7 {
		t.Fatalf("run() code = %d, want 7", code)
	}
}

func TestRunFailsWithoutRunfiles(t *testing.T) {
	getenv := func(string) string { return "" }
	var stdout, stderr bytes.Buffer
	code := run([]string{"true"}, getenv, noExecutable, nil, strings.NewReader(""), &stdout, &stderr)
	if code != 1 {
		t.Fatalf("run() code = %d, want 1", code)
	}
	if !strings.Contains(stderr.String(), "cannot locate pinned bubblewrap runfiles") {
		t.Fatalf("run() stderr = %q, want missing runfiles error", stderr.String())
	}
}
