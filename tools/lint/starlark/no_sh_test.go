package main

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"testing"
)

func writeTemp(t *testing.T, name, content string) string {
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
		rule    string
		line    int
		col     int
	}{
		{name: "clean", content: "x = 1\n", want: 0},
		{name: "bare-binary", content: "sh_binary(name = \"x\")\n", want: 1, rule: "sh_binary", line: 1, col: 1},
		{name: "bare-library", content: "sh_library(name = \"x\")\n", want: 1, rule: "sh_library", line: 1, col: 1},
		{name: "native-binary", content: "native.sh_binary(name = \"x\")\n", want: 1, rule: "sh_binary", line: 1, col: 8},
		{name: "selector-library", content: "rules.sh_library(name = \"x\")\n", want: 1, rule: "sh_library", line: 1, col: 7},
		{name: "load-only", content: "load(\":defs.bzl\", \"sh_binary\")\n", want: 0},
		{name: "comment-and-string", content: "# sh_binary is forbidden\nx = \"sh_binary\"\n", want: 0},
		{name: "earliest", content: "x = 1\nnative.sh_binary(name = \"a\")\nsh_library(name = \"b\")\n", want: 1, rule: "sh_binary", line: 2, col: 8},
		{name: "invalid", content: "x =\n", want: 2},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			path := writeTemp(t, "input.star", tt.content)
			var stdout, stderr bytes.Buffer
			got := run([]string{path}, &stdout, &stderr)
			if got != tt.want {
				t.Errorf("run(%q) = %d, want %d (stderr: %q)", tt.content, got, tt.want, stderr.String())
			}
			if tt.want == 1 {
				want := fmt.Sprintf("%s:%d:%d: %s is not allowed\n", path, tt.line, tt.col, tt.rule)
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
	path := writeTemp(t, "input.star", "sh_binary(name = \"x\")\n")
	var stdout, stderr bytes.Buffer
	got := run([]string{"--name", "tools/lint/x.bzl", path}, &stdout, &stderr)
	if got != 1 {
		t.Fatalf("run = %d, want 1 (stderr: %q)", got, stderr.String())
	}
	want := "tools/lint/x.bzl:1:1: sh_binary is not allowed\n"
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
		name     string
		content  string
		display  string
		wantLog  string
		wantCode string
	}{
		{name: "clean", content: "x = 1\n", display: "tools/lint/clean.bzl", wantLog: "", wantCode: "0\n"},
		{name: "sh-binary", content: "native.sh_binary(name = \"x\")\n", display: "tools/lint/dirty.bzl", wantLog: "tools/lint/dirty.bzl:1:8: sh_binary is not allowed\n", wantCode: "1\n"},
		{name: "parse-error", content: "x =\n", display: "tools/lint/broken.bzl", wantLog: "no_sh: ", wantCode: "2\n"},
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
			if tt.wantLog == "" {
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
