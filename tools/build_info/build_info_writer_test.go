package main

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeStatus(t *testing.T, dir, contents string) string {
	t.Helper()
	path := filepath.Join(dir, "stable-status.txt")
	if err := os.WriteFile(path, []byte(contents), 0o644); err != nil {
		t.Fatal(err)
	}
	return path
}

func TestLegacyManifestOutputIsUnchanged(t *testing.T) {
	dir := t.TempDir()
	statusPath := writeStatus(t, dir, "STABLE_GIT_TAG v1.2.3\nSTABLE_GIT_COMMIT abc123\n")
	outPath := filepath.Join(dir, "BUILD-INFO.txt")
	if err := execute([]string{statusPath, outPath}); err != nil {
		t.Fatalf("execute: %v", err)
	}
	data, err := os.ReadFile(outPath)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := string(data), "GIT_TAG=v1.2.3\nGIT_COMMIT=abc123\n"; got != want {
		t.Fatalf("manifest = %q, want %q", got, want)
	}
}

func TestExplicitManifestModeMatchesLegacyOutput(t *testing.T) {
	dir := t.TempDir()
	statusPath := writeStatus(t, dir, "STABLE_GIT_TAG v1.2.3\nSTABLE_GIT_COMMIT abc123\n")
	legacyPath := filepath.Join(dir, "legacy-BUILD-INFO.txt")
	explicitPath := filepath.Join(dir, "explicit-BUILD-INFO.txt")
	if err := execute([]string{statusPath, legacyPath}); err != nil {
		t.Fatalf("legacy execute: %v", err)
	}
	if err := execute([]string{statusPath, "manifest", explicitPath}); err != nil {
		t.Fatalf("explicit execute: %v", err)
	}
	legacy, err := os.ReadFile(legacyPath)
	if err != nil {
		t.Fatal(err)
	}
	explicit, err := os.ReadFile(explicitPath)
	if err != nil {
		t.Fatal(err)
	}
	if string(legacy) != string(explicit) {
		t.Fatalf("legacy = %q, explicit = %q", legacy, explicit)
	}
}

func TestLegacyManifestUsesUnknownPlaceholders(t *testing.T) {
	dir := t.TempDir()
	statusPath := writeStatus(t, dir, "")
	outPath := filepath.Join(dir, "BUILD-INFO.txt")
	if err := execute([]string{statusPath, outPath}); err != nil {
		t.Fatalf("execute: %v", err)
	}
	data, err := os.ReadFile(outPath)
	if err != nil {
		t.Fatal(err)
	}
	if got, want := string(data), "GIT_TAG=unknown\nGIT_COMMIT=unknown\n"; got != want {
		t.Fatalf("manifest = %q, want %q", got, want)
	}
}

func TestRustModeRendersReleaseAndUnstampedProvenance(t *testing.T) {
	dir := t.TempDir()
	cases := []struct {
		name    string
		status  string
		version string
		commit  string
	}{
		{
			name:    "release",
			status:  "STABLE_GIT_TAG v1.2.3\nSTABLE_GIT_COMMIT abc123def456\n",
			version: "1.2.3",
			commit:  "abc123def456",
		},
		{
			name:    "unstamped",
			status:  "STABLE_GIT_TAG v0.0.0\nSTABLE_GIT_COMMIT 0000000000000000000000000000000000000000\n",
			version: "0.0.0",
			commit:  "0000000000000000000000000000000000000000",
		},
		{
			name:    "missing",
			status:  "",
			version: placeholderVersion,
			commit:  placeholderCommit,
		},
		{
			name:    "non release tag",
			status:  "STABLE_GIT_TAG v1.2\nSTABLE_GIT_COMMIT deadbeef\n",
			version: placeholderVersion,
			commit:  "deadbeef",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			statusPath := writeStatus(t, dir, tc.status)
			outPath := filepath.Join(dir, tc.name+".rs")
			if err := execute([]string{statusPath, "rust", outPath}); err != nil {
				t.Fatalf("execute: %v", err)
			}
			data, err := os.ReadFile(outPath)
			if err != nil {
				t.Fatal(err)
			}
			output := string(data)
			if strings.Contains(output, "//") || strings.Contains(output, "/*") {
				t.Fatalf("rust output contains comments:\n%s", output)
			}
			want := "pub const VERSION: &str = \"" + tc.version + "\";\npub const COMMIT: &str = \"" + tc.commit + "\";\n"
			if output != want {
				t.Fatalf("rust output = %q, want %q", output, want)
			}
		})
	}
}

func TestExecuteRejectsInvalidArguments(t *testing.T) {
	dir := t.TempDir()
	statusPath := writeStatus(t, dir, "STABLE_GIT_TAG v1.2.3\nSTABLE_GIT_COMMIT abc123\n")
	outPath := filepath.Join(dir, "out")

	cases := []struct {
		name string
		args []string
	}{
		{"no args", nil},
		{"one arg", []string{statusPath}},
		{"too many args", []string{statusPath, "rust", outPath, "extra"}},
		{"unknown mode", []string{statusPath, "go", outPath}},
		{"missing status file", []string{filepath.Join(dir, "missing"), "rust", outPath}},
		{"unwritable output", []string{statusPath, "rust", filepath.Join(dir, "missing-dir", "out")}},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if err := execute(tc.args); err == nil {
				t.Fatalf("execute(%v) succeeded, want error", tc.args)
			}
		})
	}
}

func TestRunReportsErrorsOnStderr(t *testing.T) {
	var stderr bytes.Buffer
	if code := run([]string{"only"}, &stderr); code == 0 {
		t.Fatalf("run returned 0, want nonzero")
	}
	if !strings.Contains(stderr.String(), "build_info_writer:") {
		t.Fatalf("stderr = %q", stderr.String())
	}
}
