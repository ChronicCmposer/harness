// Verifies that the repository rule's generated applet headers match the
// canonical APPLETS data: applet_tables.h and NUM_APPLETS.h are byte-identical
// to the pinned 1.38.0 goldens, and applets.h contains exactly the same 401
// applet names (no stale IF_* gating or hand-edited copies).
//
// This is the Go port of the former applets_headers_test.sh. Byte comparisons
// replace cmp(1); the name extractors use the same regular expressions as the
// shell sed(1) invocations.
package main

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"testing"
)

const wantNumApplets = 401

var (
	appletEntryRe = regexp.MustCompile(`(?m)^APPLET(_ODDNAME|_NOEXEC|_NOFORK|_SCRIPTED)?\(`)
	appletNameRe  = regexp.MustCompile(`(?m)^APPLET(_ODDNAME|_NOEXEC|_NOFORK|_SCRIPTED)?\(([^,]+),.*$`)
	goldenNameRe  = regexp.MustCompile(`(?m)^"([^"]*)" "\\0"$`)
)

func TestAppletsHeaders(t *testing.T) {
	args := testArgs(os.Args[1:])
	if len(args) != 5 {
		t.Fatalf("expected applets.h, applet_tables.h, NUM_APPLETS.h, and two goldens, got %d: %v", len(args), args)
	}
	appletsH := resolveTestPath(t, args[0])
	tablesH := resolveTestPath(t, args[1])
	numH := resolveTestPath(t, args[2])
	goldenTables := resolveTestPath(t, args[3])
	goldenNum := resolveTestPath(t, args[4])

	requireIdenticalFiles(t, tablesH, goldenTables)
	requireIdenticalFiles(t, numH, goldenNum)

	numData := readFile(t, numH)
	if !hasLine(string(numData), "#define NUM_APPLETS 401") {
		t.Fatalf("NUM_APPLETS.h must define NUM_APPLETS 401")
	}

	appletsData := readFile(t, appletsH)
	if count := len(appletEntryRe.FindAll(appletsData, -1)); count != wantNumApplets {
		t.Fatalf("applets.h must contain %d APPLET entries, got %d", wantNumApplets, count)
	}

	appletNames := extractNames(t, appletNameRe, appletsData, 2)
	goldenNames := extractNames(t, goldenNameRe, readFile(t, goldenTables), 1)
	sort.Strings(appletNames)
	sort.Strings(goldenNames)

	if diff := sliceDiff(goldenNames, appletNames); diff != "" {
		t.Fatalf("applets.h names do not match applet_tables.h:\n%s", diff)
	}
}

// requireIdenticalFiles is the cmp(1) equivalent: byte-for-byte equality.
func requireIdenticalFiles(t *testing.T, gotPath, wantPath string) {
	t.Helper()
	got := readFile(t, gotPath)
	want := readFile(t, wantPath)
	if bytes.Equal(got, want) {
		return
	}
	// Report the first differing byte like cmp(1): "byte N, line L".
	n := len(got)
	if len(want) < n {
		n = len(want)
	}
	offset := n
	for i := 0; i < n; i++ {
		if got[i] != want[i] {
			offset = i
			break
		}
	}
	line := 1 + bytes.Count(got[:offset], []byte("\n"))
	t.Fatalf("%s %s differ: byte %d, line %d", gotPath, wantPath, offset+1, line)
}

func readFile(t *testing.T, path string) []byte {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", path, err)
	}
	return data
}

// hasLine reports whether any line of s equals want exactly.
func hasLine(s, want string) bool {
	for _, line := range strings.Split(s, "\n") {
		if line == want {
			return true
		}
	}
	return false
}

// extractNames applies a per-line regular expression and collects one capture
// group, mirroring the shell's sed -nE .../p | sort pipeline.
func extractNames(t *testing.T, re *regexp.Regexp, data []byte, group int) []string {
	t.Helper()
	var names []string
	for _, match := range re.FindAllSubmatch(data, -1) {
		if group >= len(match) {
			t.Fatalf("regular expression %s has no capture group %d", re, group)
		}
		names = append(names, string(match[group]))
	}
	return names
}

// sliceDiff renders the symmetric difference of two sorted slices in unified
// diff style so a mismatch names both sides.
func sliceDiff(want, got []string) string {
	inWant := make(map[string]bool, len(want))
	inGot := make(map[string]bool, len(got))
	for _, line := range want {
		inWant[line] = true
	}
	for _, line := range got {
		inGot[line] = true
	}

	var b strings.Builder
	for _, line := range want {
		if !inGot[line] {
			fmt.Fprintf(&b, "-%s\n", line)
		}
	}
	for _, line := range got {
		if !inWant[line] {
			fmt.Fprintf(&b, "+%s\n", line)
		}
	}
	return b.String()
}

// testArgs returns the positional arguments Bazel injected before any
// testing flags.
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

// resolveTestPath maps a runfiles-relative path to an absolute path using the
// Bazel test-runfiles environment, mirroring third_party/verifier.go.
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
