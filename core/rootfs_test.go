// Verifies that rootfs_base carries the Git frontend, its HTTPS remote helper
// (and https alias), the CA configuration, and the installed templates.
//
// This is the Go port of the former rootfs_test.sh. It reads the rootfs tar
// with archive/tar instead of shelling out to tar(1), and preserves every
// assertion and diagnostic from the shell test. The only external programs it
// runs are ones the original genuinely executed: ssh -V, file(1), and readelf
// (the latter only when present).
package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func TestRootfsGit(t *testing.T) {
	args := testArgs(os.Args[1:])
	if len(args) != 1 {
		t.Fatalf("expected the rootfs tar path, got %d: %v", len(args), args)
	}
	tarPath := resolveTestPath(t, args[0])

	headers := readTarHeaders(t, tarPath)

	// Every entry the shell test required. Exact header names are compared
	// rather than a rendered listing.
	for _, path := range []string{
		"bin/bazelisk",
		"bin/gh",
		"bin/git",
		"bin/git-remote-http",
		"bin/jq",
		"bin/yq",
		"bin/file",
		"bin/ssh",
		"bin/scp",
		"bin/sftp",
		"bin/ssh-add",
		"bin/ssh-agent",
		"bin/ssh-keygen",
		"bin/ssh-keyscan",
		"usr/share/misc/magic.mgc",
		"share/git-core/templates/description",
		"share/git-core/templates/info/exclude",
		"share/git-core/templates/hooks/pre-commit.sample",
		"etc/gitconfig",
	} {
		if _, ok := headers[path]; !ok {
			t.Fatalf("missing rootfs entry: %s", path)
		}
	}

	for _, check := range []struct {
		path string
		mode os.FileMode
	}{
		{"bin/bazelisk", 0o555},
		{"bin/gh", 0o555},
		{"bin/jq", 0o555},
		{"bin/yq", 0o555},
		{"bin/file", 0o555},
		{"usr/share/misc/magic.mgc", 0o644},
	} {
		requireMode(t, headers, check.path, check.mode)
	}

	// git-remote-https must alias the real HTTPS helper.
	requireSymlink(t, headers, "bin/git-remote-https", "/bin/git-remote-http",
		"bin/git-remote-https must be a symlink to /bin/git-remote-http")

	// bazel must resolve to the pinned Bazelisk binary.
	requireSymlink(t, headers, "bin/bazel", "/bin/bazelisk",
		"bin/bazel must be a symlink to /bin/bazelisk")

	// Public CA bundle alias must point at the shipped CA bundle.
	requireSymlink(t, headers, "etc/ssl/cert.pem", "/etc/ssl/certs/ca-certificates.crt",
		"etc/ssl/cert.pem must be a symlink to /etc/ssl/certs/ca-certificates.crt")

	// Template hook samples are executable; template data files are not.
	if mode := headers["share/git-core/templates/hooks/pre-commit.sample"].FileInfo().Mode().Perm(); mode != 0o755 {
		t.Fatalf("template hook samples must be executable")
	}
	if mode := headers["share/git-core/templates/info/exclude"].FileInfo().Mode().Perm(); mode != 0o644 {
		t.Fatalf("template data files must not be executable")
	}

	// libcurl must point at the shipped CA bundle.
	gitconfig := readTarFile(t, tarPath, "etc/gitconfig")
	if !strings.Contains(string(gitconfig), "sslCAInfo = /etc/ssl/certs/ca-certificates.crt") {
		t.Fatalf("etc/gitconfig must point libcurl at the shipped CA bundle")
	}

	// OpenSSH client checks: run -V, confirm static linkage, and confirm
	// scp/sftp were compiled to invoke /bin/ssh.
	binaries := []string{"ssh", "scp", "sftp", "ssh-add", "ssh-agent", "ssh-keygen", "ssh-keyscan"}
	opensshDir := t.TempDir()
	extractTarFiles(t, tarPath, opensshDir, binaries)

	sshVersion, err := exec.Command(filepath.Join(opensshDir, "bin/ssh"), "-V").CombinedOutput()
	if err != nil {
		t.Fatalf("run bin/ssh -V: %v: %s", err, sshVersion)
	}
	if !strings.Contains(string(sshVersion), "OpenSSH_10.6p2") {
		t.Fatalf("bin/ssh -V did not report OpenSSH_10.6p2: %s", sshVersion)
	}

	_, lookPathErr := exec.LookPath("readelf")
	haveReadelf := lookPathErr == nil
	for _, binary := range binaries {
		path := filepath.Join(opensshDir, "bin", binary)

		fileOut, err := exec.Command("file", path).CombinedOutput()
		if err != nil {
			t.Fatalf("run file on bin/%s: %v", binary, err)
		}
		if !strings.Contains(string(fileOut), "statically linked") {
			t.Fatalf("bin/%s must be statically linked", binary)
		}

		// Cross-check the ELF interpreter program header when readelf is
		// present; a static executable has no PT_INTERP. file(1) is the primary
		// check because some sandboxes provide a restricted ldd. A readelf
		// failure is ignored, matching the original pipeline.
		if haveReadelf {
			readelfOut, _ := exec.Command("readelf", "-l", path).CombinedOutput()
			if bytes.Contains(readelfOut, []byte("INTERP")) {
				t.Fatalf("bin/%s must not have a dynamic interpreter", binary)
			}
		}
	}

	for _, binary := range []string{"scp", "sftp"} {
		data := readTarFile(t, tarPath, "bin/"+binary)
		if !bytes.Contains(data, []byte("/bin/ssh")) {
			t.Fatalf("bin/%s must resolve the ssh program at /bin/ssh", binary)
		}
	}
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
// Bazel test-runfiles environment, mirroring third_party/verifier.go. The
// process working directory is never consulted.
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

// readTarHeaders indexes every tar entry by its exact name so presence and
// metadata checks do not depend on a rendered listing.
func readTarHeaders(t *testing.T, tarPath string) map[string]*tar.Header {
	t.Helper()
	headers := make(map[string]*tar.Header)
	for _, hdr := range tarHeaders(t, tarPath) {
		headers[hdr.Name] = hdr
	}
	return headers
}

// tarHeaders opens a (possibly gzip-compressed) tar and yields one header per
// entry.
func tarHeaders(t *testing.T, tarPath string) []*tar.Header {
	t.Helper()
	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open rootfs tar %s: %v", tarPath, err)
	}
	defer f.Close()

	reader := tarReader(t, f, tarPath)
	tr := tar.NewReader(reader)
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

// tarReader strips gzip when the file starts with the gzip magic bytes.
func tarReader(t *testing.T, f *os.File, tarPath string) io.Reader {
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

// readTarFile returns the contents of one regular file entry.
func readTarFile(t *testing.T, tarPath, name string) []byte {
	t.Helper()
	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open rootfs tar %s: %v", tarPath, err)
	}
	defer f.Close()

	tr := tar.NewReader(tarReader(t, f, tarPath))
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatalf("read rootfs tar %s: %v", tarPath, err)
		}
		if hdr.Name != name {
			continue
		}
		data, err := io.ReadAll(tr)
		if err != nil {
			t.Fatalf("read rootfs entry %s: %v", name, err)
		}
		return data
	}
	t.Fatalf("missing rootfs entry: %s", name)
	return nil
}

// extractTarFiles extracts the named regular files into root, preserving their
// executable permission bits so ssh(1) can run.
func extractTarFiles(t *testing.T, tarPath, root string, names []string) {
	t.Helper()
	want := make(map[string]bool, len(names))
	for _, name := range names {
		want["bin/"+name] = true
	}

	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open rootfs tar %s: %v", tarPath, err)
	}
	defer f.Close()

	tr := tar.NewReader(tarReader(t, f, tarPath))
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatalf("read rootfs tar %s: %v", tarPath, err)
		}
		if !want[hdr.Name] {
			continue
		}
		dest := filepath.Join(root, hdr.Name)
		if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
			t.Fatalf("mkdir parent of %s: %v", dest, err)
		}
		if err := os.WriteFile(dest, mustReadAll(t, tr, hdr.Name), 0o755); err != nil {
			t.Fatalf("write %s: %v", dest, err)
		}
		delete(want, hdr.Name)
	}
	for name := range want {
		t.Fatalf("missing rootfs entry: %s", name)
	}
}

func mustReadAll(t *testing.T, r io.Reader, name string) []byte {
	t.Helper()
	data, err := io.ReadAll(r)
	if err != nil {
		t.Fatalf("read rootfs entry %s: %v", name, err)
	}
	return data
}

// requireMode reports the rendered tar mode string (for example -r-xr-xr-x) in
// the diagnostic, matching the shell test's message.
func requireMode(t *testing.T, headers map[string]*tar.Header, path string, want os.FileMode) {
	t.Helper()
	hdr, ok := headers[path]
	if !ok {
		t.Fatalf("missing rootfs entry: %s", path)
	}
	if got := hdr.FileInfo().Mode().Perm(); got != want {
		t.Fatalf("%s must have mode %s", path, modeString(want))
	}
}

// requireSymlink asserts a symlink entry with exactly the expected target.
func requireSymlink(t *testing.T, headers map[string]*tar.Header, path, target, message string) {
	t.Helper()
	hdr, ok := headers[path]
	if !ok || hdr.Typeflag != tar.TypeSymlink || hdr.Linkname != target {
		t.Fatalf("%s", message)
	}
}

// modeString renders permission bits the way tar tvf does, e.g. -rwxr-xr-x.
func modeString(mode os.FileMode) string {
	var b [10]byte
	b[0] = '-'
	bits := []struct {
		mask os.FileMode
		char byte
	}{
		{0o400, 'r'}, {0o200, 'w'}, {0o100, 'x'},
		{0o040, 'r'}, {0o020, 'w'}, {0o010, 'x'},
		{0o004, 'r'}, {0o002, 'w'}, {0o001, 'x'},
	}
	for i, bit := range bits {
		b[i+1] = '-'
		if mode&bit.mask != 0 {
			b[i+1] = bit.char
		}
	}
	return string(b[:])
}
