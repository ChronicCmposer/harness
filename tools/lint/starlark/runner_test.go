package main

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeTestFile(t *testing.T, dir, name, content string) string {
	t.Helper()
	path := filepath.Join(dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatalf("MkdirAll(%q): %v", filepath.Dir(path), err)
	}
	if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
		t.Fatalf("WriteFile(%q): %v", path, err)
	}
	return path
}

func setup(t *testing.T) (root, manifest string) {
	t.Helper()
	root = t.TempDir()
	manifest = filepath.Join(root, "manifest.txt")
	return root, manifest
}

func TestAllPass(t *testing.T) {
	root, manifest := setup(t)
	writeTestFile(t, root, "v/f0.exit_code", "0\n")
	writeTestFile(t, root, "v/f0.log", "")
	writeTestFile(t, root, "v/f1.exit_code", "0\n")
	writeTestFile(t, root, "v/f1.log", "")
	writeTestFile(t, root, "manifest.txt", "a.bzl\tv/f0.exit_code\tv/f0.log\nb.bzl\tv/f1.exit_code\tv/f1.log\n")
	var stdout, stderr bytes.Buffer
	got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr)
	if got != 0 {
		t.Fatalf("run = %d, want 0 (stderr: %q)", got, stderr.String())
	}
	if stdout.Len() != 0 {
		t.Errorf("stdout = %q, want empty", stdout.String())
	}
}

func TestOneFailure(t *testing.T) {
	root, manifest := setup(t)
	writeTestFile(t, root, "v/f0.exit_code", "0\n")
	writeTestFile(t, root, "v/f0.log", "")
	writeTestFile(t, root, "v/f1.exit_code", "1\n")
	writeTestFile(t, root, "v/f1.log", "b.bzl:1:1: comments are not allowed\n")
	writeTestFile(t, root, "manifest.txt", "a.bzl\tv/f0.exit_code\tv/f0.log\nb.bzl\tv/f1.exit_code\tv/f1.log\n")
	var stdout, stderr bytes.Buffer
	got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr)
	if got != 1 {
		t.Fatalf("run = %d, want 1 (stderr: %q)", got, stderr.String())
	}
	out := stdout.String()
	if !strings.Contains(out, "FAIL: b.bzl\n") {
		t.Errorf("stdout = %q, want FAIL line for b.bzl", out)
	}
	if strings.Contains(out, "FAIL: a.bzl") {
		t.Errorf("stdout = %q, should not mention a.bzl", out)
	}
	if !strings.Contains(out, "b.bzl:1:1: comments are not allowed") {
		t.Errorf("stdout = %q, want log contents", out)
	}
}

func TestMultipleFailures(t *testing.T) {
	root, manifest := setup(t)
	writeTestFile(t, root, "v/f0.exit_code", "1\n")
	writeTestFile(t, root, "v/f0.log", "a.bzl:1:1: comments are not allowed\n")
	writeTestFile(t, root, "v/f1.exit_code", "0\n")
	writeTestFile(t, root, "v/f1.log", "")
	writeTestFile(t, root, "v/f2.exit_code", "2\n")
	writeTestFile(t, root, "v/f2.log", "no_comments: parse error\n")
	writeTestFile(t, root, "manifest.txt", "a.bzl\tv/f0.exit_code\tv/f0.log\nb.bzl\tv/f1.exit_code\tv/f1.log\nc.bzl\tv/f2.exit_code\tv/f2.log\n")
	var stdout, stderr bytes.Buffer
	got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr)
	if got != 1 {
		t.Fatalf("run = %d, want 1 (stderr: %q)", got, stderr.String())
	}
	out := stdout.String()
	for _, want := range []string{"FAIL: a.bzl", "FAIL: c.bzl", "a.bzl:1:1", "no_comments: parse error"} {
		if !strings.Contains(out, want) {
			t.Errorf("stdout = %q, want %q", out, want)
		}
	}
	if strings.Contains(out, "FAIL: b.bzl") {
		t.Errorf("stdout = %q, should not mention passing b.bzl", out)
	}
}

func TestMissingVerdictFailsClosed(t *testing.T) {
	root, manifest := setup(t)
	writeTestFile(t, root, "v/f0.log", "a.bzl:1:1: comments are not allowed\n")
	writeTestFile(t, root, "manifest.txt", "a.bzl\tv/f0.exit_code\tv/f0.log\n")
	var stdout, stderr bytes.Buffer
	got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr)
	if got != 1 {
		t.Fatalf("run = %d, want 1 (stderr: %q)", got, stderr.String())
	}
	out := stdout.String()
	if !strings.Contains(out, "FAIL: a.bzl\n") {
		t.Errorf("stdout = %q, want FAIL line", out)
	}
	if !strings.Contains(out, "a.bzl:1:1: comments are not allowed") {
		t.Errorf("stdout = %q, want log contents", out)
	}
}

func TestEmptyVerdictFailsClosed(t *testing.T) {
	root, manifest := setup(t)
	writeTestFile(t, root, "v/f0.exit_code", "\n")
	writeTestFile(t, root, "v/f0.log", "")
	writeTestFile(t, root, "manifest.txt", "a.bzl\tv/f0.exit_code\tv/f0.log\n")
	var stdout, stderr bytes.Buffer
	if got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr); got != 1 {
		t.Fatalf("run = %d, want 1", got)
	}
}

func TestMalformedManifest(t *testing.T) {
	tests := []struct {
		name    string
		content string
	}{
		{name: "missing-field", content: "a.bzl\tv/f0.exit_code\n"},
		{name: "extra-field", content: "a.bzl\tv/f0.exit_code\tv/f0.log\textra\n"},
		{name: "empty-display", content: "\tv/f0.exit_code\tv/f0.log\n"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			root, manifest := setup(t)
			writeTestFile(t, root, "manifest.txt", tt.content)
			var stdout, stderr bytes.Buffer
			if got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr); got != 2 {
				t.Fatalf("run = %d, want 2", got)
			}
			if stderr.Len() == 0 {
				t.Error("malformed manifest wrote no error to stderr")
			}
		})
	}
}

func TestEmptyManifestIsAnError(t *testing.T) {
	tests := []struct {
		name    string
		content string
	}{
		{name: "empty-file", content: ""},
		{name: "blank-lines", content: "\n\n"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			root, manifest := setup(t)
			writeTestFile(t, root, "manifest.txt", tt.content)
			var stdout, stderr bytes.Buffer
			if got := run([]string{"--manifest", manifest, "--root", root}, &stdout, &stderr); got != 2 {
				t.Fatalf("run = %d, want 2", got)
			}
			if !strings.Contains(stderr.String(), "empty manifest") {
				t.Errorf("stderr = %q, want empty-manifest error", stderr.String())
			}
		})
	}
}

func TestMissingManifest(t *testing.T) {
	root := t.TempDir()
	var stdout, stderr bytes.Buffer
	if got := run([]string{"--manifest", filepath.Join(root, "absent.txt"), "--root", root}, &stdout, &stderr); got != 2 {
		t.Fatalf("run = %d, want 2", got)
	}
}

func TestUsageErrors(t *testing.T) {
	for _, args := range [][]string{
		{"--bogus"},
		{"--manifest"},
		{"--root"},
	} {
		var stdout, stderr bytes.Buffer
		if got := run(args, &stdout, &stderr); got != 2 {
			t.Errorf("run(%q) = %d, want 2", args, got)
		}
	}
}
