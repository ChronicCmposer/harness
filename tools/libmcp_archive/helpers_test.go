package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func positionalArgs(argv []string) []string {
	var args []string
	for _, arg := range argv {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	return args
}

func resolveRunfile(t *testing.T, path string) string {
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

type archiveEntry struct {
	mode int64
	data []byte
}

func readArchive(t *testing.T, path string) map[string]archiveEntry {
	t.Helper()
	file, err := os.Open(path)
	if err != nil {
		t.Fatalf("open archive: %v", err)
	}
	defer file.Close()
	gz, err := gzip.NewReader(file)
	if err != nil {
		t.Fatalf("read gzip: %v", err)
	}
	defer gz.Close()
	reader := tar.NewReader(gz)
	entries := map[string]archiveEntry{}
	for {
		header, err := reader.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			t.Fatalf("read tar header: %v", err)
		}
		name := strings.TrimPrefix(header.Name, "./")
		if header.Typeflag == tar.TypeDir {
			continue
		}
		if header.Typeflag != tar.TypeReg && header.Typeflag != tar.TypeRegA {
			t.Fatalf("unexpected archive entry type %d for %q", header.Typeflag, name)
		}
		if _, exists := entries[name]; exists {
			t.Fatalf("duplicate archive entry %q", name)
		}
		data, err := io.ReadAll(reader)
		if err != nil {
			t.Fatalf("read %q: %v", name, err)
		}
		entries[name] = archiveEntry{mode: header.Mode & 0o777, data: data}
	}
	return entries
}

func requireFile(t *testing.T, entries map[string]archiveEntry, name string, want []byte) archiveEntry {
	t.Helper()
	entry, ok := entries[name]
	if !ok {
		t.Fatalf("archive missing %q", name)
	}
	if entry.mode != 0o644 {
		t.Fatalf("%s mode = %#o, want 0644", name, entry.mode)
	}
	if !bytes.Equal(entry.data, want) {
		t.Fatalf("%s content does not match its build input", name)
	}
	return entry
}

func readFile(t *testing.T, path string) []byte {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", path, err)
	}
	return data
}
