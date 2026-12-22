package main

import (
	"archive/zip"
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

func writeFile(t *testing.T, root, rel, content string) string {
	t.Helper()
	target := filepath.Join(root, filepath.FromSlash(rel))
	if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(target, []byte(content), 0o644); err != nil {
		t.Fatal(err)
	}
	return target
}

func requiredEntriesAt(t *testing.T, root string) []Entry {
	t.Helper()
	entries := make([]Entry, 0, len(requiredEntries))
	for _, rel := range requiredEntries {
		entries = append(entries, Entry{Rel: rel, Src: writeFile(t, root, rel, "X = 1\n")})
	}
	return entries
}

func TestShouldIncludePolicy(t *testing.T) {
	included := []string{
		"os.py",
		"encodings/__init__.py",
		"importlib/_bootstrap.py",
		"json/__init__.py",
		"package/module.py",
	}
	for _, rel := range included {
		if !ShouldInclude(rel) {
			t.Fatalf("expected %q to be included", rel)
		}
	}
	excluded := []string{
		"LICENSE.txt",
		"build-details.json",
		"lib-dynload/.empty",
		"config-3.15-aarch64-linux-musl/python-config.py",
		"pickle.py",
		"shelve.py",
		"pickletools.py",
		"zipimport.py",
		"_compat_pickle.py",
		"marshal.py",
		"math.py",
		"multiprocessing/__init__.py",
		"ctypes/__init__.py",
		"pkg/__pycache__/mod.cpython-315.pyc",
		"pkg/__pycache__/mod.py",
	}
	for _, rel := range excluded {
		if ShouldInclude(rel) {
			t.Fatalf("expected %q to be excluded", rel)
		}
	}
}

func TestPackIsDeterministicAndVerifies(t *testing.T) {
	root := t.TempDir()
	entries := requiredEntriesAt(t, root)
	entries = append(entries,
		Entry{Rel: "extra.py", Src: writeFile(t, root, "extra.py", "VALUE = 2\n")},
		Entry{Rel: "pickle.py", Src: writeFile(t, root, "pickle.py", "EXCLUDED = True\n")},
		Entry{Rel: "LICENSE.txt", Src: writeFile(t, root, "LICENSE.txt", "license\n")},
	)
	first := filepath.Join(t.TempDir(), "first.zip")
	if err := Pack(entries, first); err != nil {
		t.Fatalf("Pack first: %v", err)
	}
	reversed := make([]Entry, len(entries))
	for index, entry := range entries {
		reversed[len(entries)-1-index] = entry
	}
	second := filepath.Join(t.TempDir(), "second.zip")
	if err := Pack(reversed, second); err != nil {
		t.Fatalf("Pack second: %v", err)
	}
	firstBytes, err := os.ReadFile(first)
	if err != nil {
		t.Fatal(err)
	}
	secondBytes, err := os.ReadFile(second)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(firstBytes, secondBytes) {
		t.Fatal("Pack output differs across input orderings")
	}
	info, err := Verify(first, second)
	if err != nil {
		t.Fatalf("Verify: %v", err)
	}
	if info.Entries != len(requiredEntries)+1 {
		t.Fatalf("expected %d entries, got %d", len(requiredEntries)+1, info.Entries)
	}
	for _, name := range info.Names {
		if name == "pickle.py" || name == "LICENSE.txt" {
			t.Fatalf("excluded path %q is present in archive", name)
		}
	}
}

func TestPackRejectsUnsafeAndDuplicatePaths(t *testing.T) {
	root := t.TempDir()
	source := writeFile(t, root, "os.py", "X = 1\n")
	if err := Pack([]Entry{{Rel: "../escape.py", Src: source}}, filepath.Join(t.TempDir(), "unsafe.zip")); err == nil {
		t.Fatal("expected unsafe path error")
	}
	duplicate := []Entry{{Rel: "os.py", Src: source}, {Rel: "os.py", Src: source}}
	if err := Pack(duplicate, filepath.Join(t.TempDir(), "duplicate.zip")); err == nil {
		t.Fatal("expected duplicate path error")
	}
}

func TestVerifyRejectsMissingRequiredEntries(t *testing.T) {
	root := t.TempDir()
	source := writeFile(t, root, "json/__init__.py", "X = 1\n")
	archive := filepath.Join(t.TempDir(), "partial.zip")
	if err := Pack([]Entry{{Rel: "json/__init__.py", Src: source}}, archive); err != nil {
		t.Fatal(err)
	}
	if _, err := Verify(archive, ""); err == nil {
		t.Fatal("expected missing required entry error")
	}
}

func writeRawArchive(t *testing.T, files []*zip.FileHeader, contents []string) string {
	t.Helper()
	archive := filepath.Join(t.TempDir(), "raw.zip")
	out, err := os.Create(archive)
	if err != nil {
		t.Fatal(err)
	}
	writer := zip.NewWriter(out)
	for index, header := range files {
		entry, err := writer.CreateHeader(header)
		if err != nil {
			t.Fatal(err)
		}
		if _, err := entry.Write([]byte(contents[index])); err != nil {
			t.Fatal(err)
		}
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	if err := out.Close(); err != nil {
		t.Fatal(err)
	}
	return archive
}

func TestInspectRejectsInvalidArchiveLayout(t *testing.T) {
	validHeader := func(name string) *zip.FileHeader {
		header := &zip.FileHeader{Name: name, Method: zip.Deflate, ModifiedDate: fixedDosDate, ModifiedTime: fixedDosTime}
		header.SetMode(fixedMode)
		return header
	}
	unsafe := writeRawArchive(t, []*zip.FileHeader{validHeader("../evil.py")}, []string{"X = 1\n"})
	if _, err := Inspect(unsafe); err == nil {
		t.Fatal("expected unsafe path rejection")
	}
	duplicate := writeRawArchive(t, []*zip.FileHeader{validHeader("os.py"), validHeader("os.py")}, []string{"A = 1\n", "B = 2\n"})
	if _, err := Inspect(duplicate); err == nil {
		t.Fatal("expected duplicate entry rejection")
	}
	wrongTime := validHeader("os.py")
	wrongTime.ModifiedDate = 0x2221
	wrongTime.ModifiedTime = 1
	wrongTimeZip := writeRawArchive(t, []*zip.FileHeader{wrongTime}, []string{"X = 1\n"})
	if _, err := Inspect(wrongTimeZip); err == nil {
		t.Fatal("expected timestamp rejection")
	}
	wrongMode := validHeader("os.py")
	wrongMode.SetMode(0o755)
	wrongModeZip := writeRawArchive(t, []*zip.FileHeader{wrongMode}, []string{"X = 1\n"})
	if _, err := Inspect(wrongModeZip); err == nil {
		t.Fatal("expected mode rejection")
	}
	excluded := writeRawArchive(t, []*zip.FileHeader{validHeader("pickle.py")}, []string{"X = 1\n"})
	if _, err := Inspect(excluded); err == nil {
		t.Fatal("expected content policy rejection")
	}
}

func TestVerifyRejectsNonDeterministicRebuild(t *testing.T) {
	root := t.TempDir()
	entries := requiredEntriesAt(t, root)
	first := filepath.Join(t.TempDir(), "first.zip")
	if err := Pack(entries, first); err != nil {
		t.Fatal(err)
	}
	changed := requiredEntriesAt(t, root)
	changed[0].Src = writeFile(t, root, "ast.py", "X = 2\n")
	second := filepath.Join(t.TempDir(), "second.zip")
	if err := Pack(changed, second); err != nil {
		t.Fatal(err)
	}
	if _, err := Verify(first, second); err == nil {
		t.Fatal("expected deterministic rebuild mismatch")
	}
}
