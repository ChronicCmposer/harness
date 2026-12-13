package main

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

func writeFile(t *testing.T, name, content string) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), name)
	if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
		t.Fatalf("WriteFile(%q): %v", path, err)
	}
	return path
}

func TestRun(t *testing.T) {
	tests := []struct {
		name    string
		content string
		want    int
		line    int
		col     int
	}{
		{name: "clean", content: "x = 1\n", want: 0},
		{name: "whole-line", content: "# hi\nx = 1\n", want: 1, line: 1, col: 1},
		{name: "suffix", content: "x = 1 # t\n", want: 1, line: 1, col: 7},
		{name: "comment-only", content: "# c\n", want: 1, line: 1, col: 1},
		{name: "nested", content: "def f():\n # i\n return 1\n", want: 1, line: 2, col: 2},
		{name: "eof", content: "x = 1\n# eof\n", want: 1, line: 2, col: 1},
		{name: "invalid", content: "x =\n", want: 2},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			path := writeFile(t, "input.star", tt.content)
			var stdout, stderr bytes.Buffer
			got := run([]string{path}, &stdout, &stderr)
			if got != tt.want {
				t.Errorf("run(%q) = %d, want %d (stderr: %q)", tt.content, got, tt.want, stderr.String())
			}
			if tt.want == 1 {
				want := fmt.Sprintf("%s:%d:%d: comments are not allowed\n", path, tt.line, tt.col)
				if stdout.String() != want {
					t.Errorf("run(%q) stdout = %q, want %q", tt.content, stdout.String(), want)
				}
			}
			if tt.want == 0 && stdout.Len() != 0 {
				t.Errorf("run(%q) wrote stdout for a clean file: %q", tt.content, stdout.String())
			}
			if tt.want == 2 && stderr.Len() == 0 {
				t.Errorf("run(%q) returned error code with empty stderr", tt.content)
			}
		})
	}
}

func TestRunArgs(t *testing.T) {
	tests := []struct {
		name string
		args []string
	}{
		{name: "zero", args: nil},
		{name: "extra", args: []string{"a", "b"}},
		{name: "unknown-flag", args: []string{"--quiet", "a"}},
		{name: "log-without-exit", args: []string{"--log", "l", "a"}},
		{name: "exit-without-log", args: []string{"--exit-code", "c", "a"}},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			var stdout, stderr bytes.Buffer
			if got := run(tt.args, &stdout, &stderr); got != 2 {
				t.Errorf("run(%q) = %d, want 2", tt.args, got)
			}
			if stderr.Len() == 0 {
				t.Errorf("run(%q) wrote no usage to stderr", tt.args)
			}
		})
	}
}

func TestRunUnreadable(t *testing.T) {
	path := filepath.Join(t.TempDir(), "missing.star")
	var stdout, stderr bytes.Buffer
	if got := run([]string{path}, &stdout, &stderr); got != 2 {
		t.Errorf("run(%q) = %d, want 2", path, got)
	}
	if stderr.Len() == 0 {
		t.Error("run on unreadable path wrote no error to stderr")
	}
}

func TestRunDisplayName(t *testing.T) {
	path := writeFile(t, "input.star", "# hi\nx = 1\n")
	var stdout, stderr bytes.Buffer
	got := run([]string{"--name", "tools/lint/x.bzl", path}, &stdout, &stderr)
	if got != 1 {
		t.Fatalf("run = %d, want 1 (stderr: %q)", got, stderr.String())
	}
	want := fmt.Sprintf("%s:%d:%d: comments are not allowed\n", "tools/lint/x.bzl", 1, 1)
	if stdout.String() != want {
		t.Errorf("stdout = %q, want %q", stdout.String(), want)
	}
}

func TestRunNameMissingFile(t *testing.T) {
	var stdout, stderr bytes.Buffer
	if got := run([]string{"--name", "x"}, &stdout, &stderr); got != 2 {
		t.Errorf("run([--name x]) = %d, want 2", got)
	}
}

func TestRunVerdictMode(t *testing.T) {
	tests := []struct {
		name      string
		content   string
		display   string
		wantLog   string
		wantCode  string
		logHasDis bool
	}{
		{name: "clean", content: "x = 1\n", display: "tools/lint/clean.bzl", wantLog: "", wantCode: "0\n"},
		{name: "comment", content: "# hi\nx = 1\n", display: "tools/lint/dirty.bzl", wantLog: "tools/lint/dirty.bzl:1:1: comments are not allowed\n", wantCode: "1\n", logHasDis: true},
		{name: "parse-error", content: "x =\n", display: "tools/lint/broken.bzl", wantLog: "no_comments: ", wantCode: "2\n"},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			dir := t.TempDir()
			path := filepath.Join(dir, "input.star")
			if err := os.WriteFile(path, []byte(tt.content), 0o600); err != nil {
				t.Fatalf("WriteFile: %v", err)
			}
			logPath := filepath.Join(dir, "verdict.log")
			exitPath := filepath.Join(dir, "verdict.exit_code")
			var stdout, stderr bytes.Buffer
			got := run([]string{"--log", logPath, "--exit-code", exitPath, "--name", tt.display, path}, &stdout, &stderr)
			if got != 0 {
				t.Fatalf("run verdict mode = %d, want 0 (stderr: %q)", got, stderr.String())
			}
			log, err := os.ReadFile(logPath)
			if err != nil {
				t.Fatalf("read log: %v", err)
			}
			if tt.logHasDis {
				if string(log) != tt.wantLog {
					t.Errorf("log = %q, want %q", string(log), tt.wantLog)
				}
			} else if tt.wantLog == "" {
				if len(log) != 0 {
					t.Errorf("log = %q, want empty", string(log))
				}
			} else if want := tt.wantLog; len(string(log)) < len(want) || string(log)[:len(want)] != want {
				t.Errorf("log = %q, want prefix %q", string(log), want)
			}
			code, err := os.ReadFile(exitPath)
			if err != nil {
				t.Fatalf("read exit-code: %v", err)
			}
			if string(code) != tt.wantCode {
				t.Errorf("exit-code = %q, want %q", string(code), tt.wantCode)
			}
		})
	}
}
