package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func writeTarGz(t *testing.T, path string, entries map[string]string) {
	t.Helper()
	file, err := os.Create(path)
	if err != nil {
		t.Fatal(err)
	}
	gz := gzip.NewWriter(file)
	tw := tar.NewWriter(gz)
	for name, body := range entries {
		if body == "<dir>" {
			if err := tw.WriteHeader(&tar.Header{Name: name, Mode: 0o755, Typeflag: tar.TypeDir}); err != nil {
				t.Fatal(err)
			}
			continue
		}
		if err := tw.WriteHeader(&tar.Header{Name: name, Mode: 0o644, Size: int64(len(body)), Typeflag: tar.TypeReg}); err != nil {
			t.Fatal(err)
		}
		if _, err := tw.Write([]byte(body)); err != nil {
			t.Fatal(err)
		}
	}
	if err := tw.Close(); err != nil {
		t.Fatal(err)
	}
	if err := gz.Close(); err != nil {
		t.Fatal(err)
	}
	if err := file.Close(); err != nil {
		t.Fatal(err)
	}
}

func TestBuildIndexSchema(t *testing.T) {
	dir := t.TempDir()
	bArchive := filepath.Join(dir, "b.tar.gz")
	aArchive := filepath.Join(dir, "a.tar.gz")
	writeTarGz(t, bArchive, map[string]string{
		"z.ts":     "z",
		"sub/":     "<dir>",
		"sub/a.ts": "a",
	})
	writeTarGz(t, aArchive, map[string]string{"./x.ts": "x"})

	index, err := buildIndex([]string{"zeta=" + bArchive, "alpha=" + aArchive})
	if err != nil {
		t.Fatal(err)
	}
	if len(index.Plugins) != 2 {
		t.Fatalf("got %d plugins", len(index.Plugins))
	}
	if index.Plugins[0].Name != "alpha" || index.Plugins[1].Name != "zeta" {
		t.Fatalf("plugins not sorted: %#v", index.Plugins)
	}
	alpha := index.Plugins[0]
	if alpha.Archive != "a.tar.gz" || len(alpha.SHA256) != 64 {
		t.Fatalf("unexpected alpha entry: %#v", alpha)
	}
	if len(alpha.Paths) != 1 || alpha.Paths[0] != "x.ts" {
		t.Fatalf("unexpected alpha paths: %#v", alpha.Paths)
	}
	zeta := index.Plugins[1]
	if len(zeta.Paths) != 2 || zeta.Paths[0] != "sub/a.ts" || zeta.Paths[1] != "z.ts" {
		t.Fatalf("unexpected zeta paths: %#v", zeta.Paths)
	}
	data, err := json.Marshal(index)
	if err != nil {
		t.Fatal(err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(data, &decoded); err != nil {
		t.Fatal(err)
	}
	if _, ok := decoded["plugins"]; !ok {
		t.Fatalf("expected top-level plugins field: %s", data)
	}
}

func TestRunWritesOutput(t *testing.T) {
	dir := t.TempDir()
	archive := filepath.Join(dir, "p.tar.gz")
	writeTarGz(t, archive, map[string]string{"a.ts": "a"})
	out := filepath.Join(dir, "index.json")
	var stdout bytes.Buffer
	if err := run([]string{"-out", out, "p=" + archive}, &stdout); err != nil {
		t.Fatal(err)
	}
	data, err := os.ReadFile(out)
	if err != nil {
		t.Fatal(err)
	}
	var index indexFile
	if err := json.Unmarshal(data, &index); err != nil {
		t.Fatal(err)
	}
	if len(index.Plugins) != 1 || index.Plugins[0].Name != "p" {
		t.Fatalf("unexpected index: %#v", index)
	}
}

func TestBuildIndexExplicitArchiveName(t *testing.T) {
	dir := t.TempDir()
	archive := filepath.Join(dir, "rule_output_basename.tar.gz")
	writeTarGz(t, archive, map[string]string{"index.ts": "x"})

	index, err := buildIndex([]string{"current-time=current-time.tar.gz=" + archive})
	if err != nil {
		t.Fatal(err)
	}
	if len(index.Plugins) != 1 {
		t.Fatalf("got %d plugins", len(index.Plugins))
	}
	entry := index.Plugins[0]
	if entry.Name != "current-time" || entry.Archive != "current-time.tar.gz" {
		t.Fatalf("unexpected entry: %#v", entry)
	}
}
