// Verifies that the rootfs images ship GNU grep 3.12 with PCRE2 10.50 instead
// of BusyBox grep: the binaries are static stripped ELF files, -P/-E/-F/-r,
// --color and binary detection work, egrep/fgrep are the upstream warning
// scripts, and BusyBox no longer has the grep/egrep/fgrep applets.
//
// This test is intentionally pure Go apart from executing the extracted
// binaries; it composes the rootfs tarballs directly and needs no bwrap.
package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"debug/elf"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

type grepRootfsFile struct {
	hdr  *tar.Header
	data []byte
}

type grepRootfs struct {
	files map[string]grepRootfsFile
}

func readGrepRootfs(t *testing.T, tarPath string) *grepRootfs {
	t.Helper()
	f, err := os.Open(tarPath)
	if err != nil {
		t.Fatalf("open rootfs tar %s: %v", tarPath, err)
	}
	defer f.Close()

	var r io.Reader = f
	head := make([]byte, 2)
	n, err := io.ReadFull(f, head)
	if err != nil && err != io.ErrUnexpectedEOF && err != io.EOF {
		t.Fatalf("read rootfs tar %s: %v", tarPath, err)
	}
	if _, err := f.Seek(0, io.SeekStart); err != nil {
		t.Fatalf("rewind rootfs tar %s: %v", tarPath, err)
	}
	if n == 2 && head[0] == 0x1f && head[1] == 0x8b {
		gz, err := gzip.NewReader(f)
		if err != nil {
			t.Fatalf("open gzip layer %s: %v", tarPath, err)
		}
		defer gz.Close()
		r = gz
	}

	tr := tar.NewReader(r)
	rootfs := &grepRootfs{files: make(map[string]grepRootfsFile)}
	wanted := map[string]bool{
		"bin/grep":    true,
		"bin/egrep":   true,
		"bin/fgrep":   true,
		"bin/busybox": true,
	}
	for {
		hdr, err := tr.Next()
		if err == io.EOF {
			break
		}
		if err != nil {
			t.Fatalf("read rootfs tar %s: %v", tarPath, err)
		}
		entry := grepRootfsFile{hdr: hdr}
		if wanted[hdr.Name] {
			data, err := io.ReadAll(tr)
			if err != nil {
				t.Fatalf("read %s from %s: %v", hdr.Name, tarPath, err)
			}
			entry.data = data
		}
		rootfs.files[hdr.Name] = entry
	}
	return rootfs
}

func extractGrepRootfs(t *testing.T, rootfs *grepRootfs) string {
	t.Helper()
	root := t.TempDir()
	for name, entry := range rootfs.files {
		if name != "bin/grep" && name != "bin/egrep" && name != "bin/fgrep" && name != "bin/busybox" {
			continue
		}
		dest := filepath.Join(root, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
			t.Fatalf("mkdir %s: %v", filepath.Dir(dest), err)
		}
		if err := os.WriteFile(dest, entry.data, 0o755); err != nil {
			t.Fatalf("write %s: %v", dest, err)
		}
	}
	return root
}

func requireGrepRegular(t *testing.T, rootfs *grepRootfs, name string) []byte {
	t.Helper()
	entry, ok := rootfs.files[name]
	if !ok {
		t.Fatalf("missing rootfs entry: %s", name)
	}
	if entry.hdr.Typeflag != tar.TypeReg {
		t.Fatalf("%s must be a regular file, got type %d", name, entry.hdr.Typeflag)
	}
	if entry.hdr.FileInfo().Mode().Perm()&0o111 == 0 {
		t.Fatalf("%s must be executable", name)
	}
	return entry.data
}

func requireGrepStrippedELF(t *testing.T, name string, data []byte) {
	t.Helper()
	ef, err := elf.NewFile(bytes.NewReader(data))
	if err != nil {
		t.Fatalf("%s must be an ELF file: %v", name, err)
	}
	defer ef.Close()
	for _, prog := range ef.Progs {
		if prog.Type == elf.PT_INTERP {
			t.Fatalf("%s must be statically linked (found PT_INTERP)", name)
		}
	}
	if sec := ef.SectionByType(elf.SHT_SYMTAB); sec != nil {
		t.Fatalf("%s must be stripped (found .symtab)", name)
	}
	for _, sec := range ef.Sections {
		if strings.HasPrefix(sec.Name, ".debug_") || strings.HasPrefix(sec.Name, ".zdebug_") {
			t.Fatalf("%s must be stripped (found section %s)", name, sec.Name)
		}
	}
}

func grepRun(t *testing.T, root, name string, args ...string) (string, error) {
	t.Helper()
	cmd := exec.Command(filepath.Join(root, "bin", name), args...)
	cmd.Env = append(os.Environ(), "PATH="+filepath.Join(root, "bin")+":/usr/bin:/bin")
	out, err := cmd.CombinedOutput()
	return string(out), err
}

func checkGrepRootfs(t *testing.T, tarPath string) {
	t.Helper()
	rootfs := readGrepRootfs(t, tarPath)

	// grep, egrep and fgrep are ordinary executable files, not BusyBox links.
	grepData := requireGrepRegular(t, rootfs, "bin/grep")
	egrepData := requireGrepRegular(t, rootfs, "bin/egrep")
	fgrepData := requireGrepRegular(t, rootfs, "bin/fgrep")
	requireGrepRegular(t, rootfs, "bin/busybox")
	requireGrepStrippedELF(t, "bin/grep", grepData)

	const egrepScript = "#!/bin/sh\ncmd=${0##*/}\necho \"$cmd: warning: $cmd is obsolescent; using grep -E\" >&2\nexec grep -E \"$@\"\n"
	const fgrepScript = "#!/bin/sh\ncmd=${0##*/}\necho \"$cmd: warning: $cmd is obsolescent; using grep -F\" >&2\nexec grep -F \"$@\"\n"
	if string(egrepData) != egrepScript {
		t.Fatalf("bin/egrep is not the upstream generated script:\n%s", egrepData)
	}
	if string(fgrepData) != fgrepScript {
		t.Fatalf("bin/fgrep is not the upstream generated script:\n%s", fgrepData)
	}

	root := extractGrepRootfs(t, rootfs)

	version, err := grepRun(t, root, "grep", "--version")
	if err != nil {
		t.Fatalf("grep --version failed: %v: %s", err, version)
	}
	if !strings.Contains(version, "grep (GNU grep) 3.12") {
		t.Fatalf("grep --version must report grep (GNU grep) 3.12: %s", version)
	}
	if !strings.Contains(version, "grep -P uses PCRE2 10.50") {
		t.Fatalf("grep --version must report PCRE2 10.50 support: %s", version)
	}

	work := t.TempDir()
	writeGrepInput := func(name, content string) string {
		path := filepath.Join(work, name)
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatalf("write %s: %v", path, err)
		}
		return path
	}

	inputs := writeGrepInput("inputs.txt", "abc\n123\n")
	out, err := grepRun(t, root, "grep", "-P", `\d+`, inputs)
	if err != nil || out != "123\n" {
		t.Fatalf("grep -P \\d+ = %q, err=%v; want %q", out, err, "123\n")
	}
	out, err = grepRun(t, root, "grep", "-E", "a.c", inputs)
	if err != nil || out != "abc\n" {
		t.Fatalf("grep -E a.c = %q, err=%v; want %q", out, err, "abc\n")
	}
	literalInput := writeGrepInput("literal.txt", "a.c\nabc\n")
	out, err = grepRun(t, root, "grep", "-F", "a.c", literalInput)
	if err != nil || out != "a.c\n" {
		t.Fatalf("grep -F a.c = %q, err=%v; want only the literal line", out, err)
	}

	recursiveDir := filepath.Join(work, "recursive")
	if err := os.MkdirAll(filepath.Join(recursiveDir, "nested"), 0o755); err != nil {
		t.Fatalf("mkdir recursive tree: %v", err)
	}
	if err := os.WriteFile(filepath.Join(recursiveDir, "nested", "match.txt"), []byte("needle here\n"), 0o644); err != nil {
		t.Fatalf("write recursive match: %v", err)
	}
	out, err = grepRun(t, root, "grep", "-r", "needle", recursiveDir)
	if err != nil || !strings.Contains(out, "needle here") || !strings.Contains(out, "match.txt") {
		t.Fatalf("grep -r needle = %q, err=%v", out, err)
	}

	colorInput := writeGrepInput("color.txt", "foo\nbar\n")
	out, err = grepRun(t, root, "grep", "--color=always", "foo", colorInput)
	if err != nil || !strings.Contains(out, "\x1b[") || !strings.Contains(out, "foo") {
		t.Fatalf("grep --color=always = %q, err=%v; want ANSI-colored match", out, err)
	}

	binaryInput := writeGrepInput("binary.dat", "a\x00b\nabc\n")
	out, err = grepRun(t, root, "grep", "abc", binaryInput)
	if err != nil || !strings.Contains(out, "binary file matches") || strings.Contains(out, "abc\n") {
		t.Fatalf("grep default binary detection = %q, err=%v", out, err)
	}
	out, err = grepRun(t, root, "grep", "-a", "abc", binaryInput)
	if err != nil || !strings.Contains(out, "abc\n") {
		t.Fatalf("grep -a binary input = %q, err=%v", out, err)
	}

	if out, err := grepRun(t, root, "grep", "needle", recursiveDir+"/nested/match.txt"); err != nil || out != "needle here\n" {
		t.Fatalf("grep match exit code = %q, err=%v; want successful match", out, err)
	}
	if out, err := grepRun(t, root, "grep", "absent-pattern", recursiveDir+"/nested/match.txt"); err == nil {
		t.Fatalf("grep no-match must fail with exit 1, got output %q", out)
	} else if exitErr, ok := err.(*exec.ExitError); !ok || exitErr.ExitCode() != 1 {
		t.Fatalf("grep no-match exit = %v, want exit 1", err)
	}
	if out, err := grepRun(t, root, "grep", "needle", filepath.Join(work, "missing")); err == nil {
		t.Fatalf("grep missing file must exit 2, got output %q", out)
	} else if exitErr, ok := err.(*exec.ExitError); !ok || exitErr.ExitCode() != 2 {
		t.Fatalf("grep missing-file exit = %v, want exit 2", err)
	}

	out, err = grepRun(t, root, "egrep", "a.c", literalInput)
	if err != nil || !strings.Contains(out, "a.c\n") || !strings.Contains(out, "abc\n") || !strings.Contains(out, "egrep: warning: egrep is obsolescent; using grep -E") {
		t.Fatalf("egrep output = %q, err=%v", out, err)
	}
	out, err = grepRun(t, root, "fgrep", "a.c", literalInput)
	if err != nil || strings.Contains(out, "abc\n") || !strings.Contains(out, "a.c\n") || !strings.Contains(out, "fgrep: warning: fgrep is obsolescent; using grep -F") {
		t.Fatalf("fgrep output = %q, err=%v", out, err)
	}

	busybox := filepath.Join(root, "bin", "busybox")
	list, err := exec.Command(busybox, "--list").CombinedOutput()
	if err != nil {
		t.Fatalf("busybox --list failed: %v: %s", err, list)
	}
	for _, applet := range []string{"grep", "egrep", "fgrep"} {
		for _, line := range strings.Split(string(list), "\n") {
			if line == applet {
				t.Fatalf("busybox --list still contains removed applet %q", applet)
			}
		}
	}
	cmd := exec.Command(busybox, "grep", "x")
	bbOut, err := cmd.CombinedOutput()
	if err == nil {
		t.Fatalf("busybox grep must fail after applet removal")
	}
	if exitErr, ok := err.(*exec.ExitError); !ok || exitErr.ExitCode() != 127 || !strings.Contains(string(bbOut), "applet not found") {
		t.Fatalf("busybox grep = %q, err=%v; want exit 127 with applet not found", bbOut, err)
	}
}

func grepTestArgs(argv []string) []string {
	var args []string
	for _, arg := range argv {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	return args
}

func grepResolveTestPath(t *testing.T, path string) string {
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

func TestRootfsGrep(t *testing.T) {
	args := grepTestArgs(os.Args[1:])
	if len(args) != 2 {
		t.Fatalf("expected rootfs_base and playwright_rootfs tars, got %d: %v", len(args), args)
	}
	for _, arg := range args {
		tarPath := grepResolveTestPath(t, arg)
		t.Run(filepath.Base(tarPath), func(t *testing.T) { checkGrepRootfs(t, tarPath) })
	}
}
