package main

import (
	"archive/tar"
	"compress/gzip"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeArchive(t *testing.T, entries map[string]string) string {
	t.Helper()
	archive := filepath.Join(t.TempDir(), "test.tgz")
	f, err := os.Create(archive)
	if err != nil {
		t.Fatal(err)
	}
	gz := gzip.NewWriter(f)
	tw := tar.NewWriter(gz)
	for name, content := range entries {
		hdr := &tar.Header{Name: name, Mode: 0o644, Size: int64(len(content)), Typeflag: tar.TypeReg}
		if err := tw.WriteHeader(hdr); err != nil {
			t.Fatal(err)
		}
		if _, err := tw.Write([]byte(content)); err != nil {
			t.Fatal(err)
		}
	}
	if err := tw.Close(); err != nil {
		t.Fatal(err)
	}
	if err := gz.Close(); err != nil {
		t.Fatal(err)
	}
	if err := f.Close(); err != nil {
		t.Fatal(err)
	}
	return archive
}

func TestExtractSelectedSlice(t *testing.T) {
	archive := writeArchive(t, map[string]string{
		"package/package.json":                 "{}",
		"package/dist/a.js":                    "a",
		"package/lib/b.js":                     "b",
		"package/bin/napi-v6/linux/arm64/f.so": "f",
		"package/bin/napi-v6/linux/x64/g.so":   "g",
		"package/other/skip.txt":               "skip",
	})
	out := filepath.Join(t.TempDir(), "onnxruntime-node")
	err := extract(archive, out, "package", []string{
		"package/package.json",
		"package/dist/",
		"package/lib/",
		"package/bin/napi-v6/linux/arm64/",
	})
	if err != nil {
		t.Fatalf("extract returned error: %v", err)
	}
	for _, rel := range []string{"package.json", "dist/a.js", "lib/b.js", "bin/napi-v6/linux/arm64/f.so"} {
		if _, err := os.Stat(filepath.Join(out, rel)); err != nil {
			t.Fatalf("expected %s in output: %v", rel, err)
		}
	}
	for _, rel := range []string{"bin/napi-v6/linux/x64/g.so", "other/skip.txt"} {
		if _, err := os.Stat(filepath.Join(out, rel)); err == nil {
			t.Fatalf("unexpected %s in output", rel)
		}
	}
}

func TestExtractAllAfterStripPrefix(t *testing.T) {
	archive := writeArchive(t, map[string]string{
		"package/package.json": "{}",
		"package/lib/index.js": "x",
	})
	out := filepath.Join(t.TempDir(), "onnxruntime-common")
	if err := extract(archive, out, "package", nil); err != nil {
		t.Fatalf("extract returned error: %v", err)
	}
	if _, err := os.Stat(filepath.Join(out, "lib/index.js")); err != nil {
		t.Fatalf("expected lib/index.js: %v", err)
	}
}

func TestExtractRejectsUnsafePathAndMissingInclude(t *testing.T) {
	archive := writeArchive(t, map[string]string{
		"package/package.json": "{}",
	})
	out := filepath.Join(t.TempDir(), "out")
	if err := extract(archive, out, "package", []string{"package/missing/"}); err == nil || !strings.Contains(err.Error(), "did not match") {
		t.Fatalf("expected unmatched include error, got %v", err)
	}
	unsafe := writeArchive(t, map[string]string{
		"../escape": "bad",
	})
	if err := extract(unsafe, filepath.Join(t.TempDir(), "out2"), "package", nil); err == nil || !strings.Contains(err.Error(), "unsafe archive member path") {
		t.Fatalf("expected unsafe path error, got %v", err)
	}
}
