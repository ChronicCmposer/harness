// Verifies that the rootfs BusyBox applet table and the /bin/<applet> symlinks
// come from the same canonical APPLETS data: busybox --list must equal the
// tar's bin/<applet> -> /bin/busybox symlink set, with 404 applets and no sh
// applet.
//
// This is the Go port of the former rootfs_applets_test.sh. It extracts
// bin/busybox from the tar into a temp dir so it can execute the real binary,
// and compares its applet list against the tar's symlink set.
package main

import (
	"archive/tar"
	"compress/gzip"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

const wantAppletCount = 404

func TestRootfsApplets(t *testing.T) {
	args := testArgs(os.Args[1:])
	if len(args) != 1 {
		t.Fatalf("expected the rootfs tar path, got %d: %v", len(args), args)
	}
	tarPath := resolveTestPath(t, args[0])

	work := t.TempDir()
	extractBusybox(t, tarPath, work)

	busybox := filepath.Join(work, "bin/busybox")
	if err := os.Chmod(busybox, 0o755); err != nil {
		t.Fatalf("chmod busybox: %v", err)
	}
	listOut, err := exec.Command(busybox, "--list").CombinedOutput()
	if err != nil {
		t.Fatalf("run busybox --list: %v: %s", err, listOut)
	}

	applets := splitLines(string(listOut))
	symlinks := busyboxSymlinkApplets(t, tarPath)

	if len(applets) != wantAppletCount {
		t.Fatalf("busybox --list must contain %d applets, got %d", wantAppletCount, len(applets))
	}
	if len(symlinks) != wantAppletCount {
		t.Fatalf("rootfs must contain %d bin/<applet> -> /bin/busybox symlinks, got %d", wantAppletCount, len(symlinks))
	}
	if containsLine(applets, "sh") {
		t.Fatalf("busybox --list must not contain sh")
	}
	if containsLine(symlinks, "sh") {
		t.Fatalf("bin/sh must not point at busybox")
	}

	// busybox --list is emitted in sorted order, and the shell compared it
	// directly against the sorted symlink list, so preserve that order
	// sensitivity rather than comparing unordered sets.
	sort.Strings(symlinks)
	if diff := orderedDiff(symlinks, applets); diff != "" {
		t.Fatalf("busybox --list and rootfs busybox symlinks differ:\n%s", diff)
	}

	headers := readRootfsHeaders(t, tarPath)
	requireRootfsSymlink(t, headers, "bin/sh", "/bin/bash",
		"bin/sh must be a symlink to /bin/bash")
	requireRootfsSymlink(t, headers, "bin/git-remote-https", "/bin/git-remote-http",
		"bin/git-remote-https must be a symlink to /bin/git-remote-http")
}

// splitLines returns the non-empty lines of s.
func splitLines(s string) []string {
	var lines []string
	for _, line := range strings.Split(s, "\n") {
		if line != "" {
			lines = append(lines, line)
		}
	}
	return lines
}

func containsLine(lines []string, want string) bool {
	for _, line := range lines {
		if line == want {
			return true
		}
	}
	return false
}

// orderedDiff renders the difference between two ordered slices in unified
// diff style, preserving the shell diff's order sensitivity.
func orderedDiff(want, got []string) string {
	common := 0
	for common < len(want) && common < len(got) && want[common] == got[common] {
		common++
	}

	var b strings.Builder
	for _, line := range want[common:] {
		fmt.Fprintf(&b, "-%s\n", line)
	}
	for _, line := range got[common:] {
		fmt.Fprintf(&b, "+%s\n", line)
	}
	return b.String()
}

// busyboxSymlinkApplets returns the applet names whose tar entry is exactly
// bin/<applet> -> /bin/busybox.
func busyboxSymlinkApplets(t *testing.T, tarPath string) []string {
	t.Helper()
	var applets []string
	for _, hdr := range tarHeaders(t, tarPath) {
		if hdr.Typeflag != tar.TypeSymlink || hdr.Linkname != "/bin/busybox" {
			continue
		}
		applet, ok := strings.CutPrefix(hdr.Name, "bin/")
		if !ok || applet == "" || strings.Contains(applet, "/") {
			continue
		}
		applets = append(applets, applet)
	}
	return applets
}

func readRootfsHeaders(t *testing.T, tarPath string) map[string]*tar.Header {
	t.Helper()
	headers := make(map[string]*tar.Header)
	for _, hdr := range tarHeaders(t, tarPath) {
		headers[hdr.Name] = hdr
	}
	return headers
}

func requireRootfsSymlink(t *testing.T, headers map[string]*tar.Header, path, target, message string) {
	t.Helper()
	hdr, ok := headers[path]
	if !ok || hdr.Typeflag != tar.TypeSymlink || hdr.Linkname != target {
		t.Fatalf("%s", message)
	}
}

// extractBusybox extracts bin/busybox into root.
func extractBusybox(t *testing.T, tarPath, root string) {
	t.Helper()
	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open rootfs tar %s: %v", tarPath, err)
	}
	defer f.Close()

	tr := tar.NewReader(rootfsTarReader(t, f, tarPath))
	found := false
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatalf("read rootfs tar %s: %v", tarPath, err)
		}
		if hdr.Name != "bin/busybox" {
			continue
		}
		dest := filepath.Join(root, "bin/busybox")
		if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
			t.Fatalf("mkdir parent of %s: %v", dest, err)
		}
		data, err := io.ReadAll(tr)
		if err != nil {
			t.Fatalf("read bin/busybox: %v", err)
		}
		if err := os.WriteFile(dest, data, 0o755); err != nil {
			t.Fatalf("write bin/busybox: %v", err)
		}
		found = true
	}
	if !found {
		t.Fatalf("missing rootfs entry: bin/busybox")
	}
}

// tarHeaders yields one header per entry of a possibly gzipped tar.
func tarHeaders(t *testing.T, tarPath string) []*tar.Header {
	t.Helper()
	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open rootfs tar %s: %v", tarPath, err)
	}
	defer f.Close()

	tr := tar.NewReader(rootfsTarReader(t, f, tarPath))
	var headers []*tar.Header
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatalf("read rootfs tar %s: %v", tarPath, err)
		}
		headers = append(headers, hdr)
	}
	return headers
}

// rootfsTarReader strips gzip when the file starts with the gzip magic bytes.
func rootfsTarReader(t *testing.T, f *os.File, tarPath string) io.Reader {
	t.Helper()
	magic := make([]byte, 2)
	n, err := io.ReadFull(f, magic)
	if err != nil && err != io.ErrUnexpectedEOF && err != io.EOF {
		t.Fatalf("read rootfs tar magic %s: %v", tarPath, err)
	}
	if _, err := f.Seek(0, io.SeekStart); err != nil {
		t.Fatalf("rewind rootfs tar %s: %v", tarPath, err)
	}
	if n == 2 && magic[0] == 0x1f && magic[1] == 0x8b {
		gz, err := gzip.NewReader(f)
		if err != nil {
			t.Fatalf("gzip reader for rootfs tar %s: %v", tarPath, err)
		}
		return gz
	}
	return f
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
