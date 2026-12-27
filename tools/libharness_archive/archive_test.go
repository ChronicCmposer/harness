package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"debug/elf"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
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

func TestLibharnessReleaseArchiveLayout(t *testing.T) {
	args := positionalArgs(os.Args[1:])
	if len(args) != 5 {
		t.Fatalf("expected archive, build info, library, header, and readme inputs, got %v", args)
	}
	archivePath := resolveRunfile(t, args[0])
	inputPaths := map[string]string{
		"BUILD-INFO.txt":       resolveRunfile(t, args[1]),
		"lib/libharness.a":     resolveRunfile(t, args[2]),
		"include/libharness.h": resolveRunfile(t, args[3]),
		"README.md":            resolveRunfile(t, args[4]),
	}
	entries := readArchive(t, archivePath)
	names := make([]string, 0, len(entries))
	for name := range entries {
		names = append(names, name)
	}
	sort.Strings(names)
	expected := []string{"BUILD-INFO.txt", "README.md", "include/libharness.h", "lib/libharness.a"}
	if strings.Join(names, "\n") != strings.Join(expected, "\n") {
		t.Fatalf("archive entries = %v, want %v", names, expected)
	}
	for name, path := range inputPaths {
		requireFile(t, entries, name, readFile(t, path))
	}
	library := entries["lib/libharness.a"].data
	if !bytes.HasPrefix(library, []byte("!<arch>\n")) {
		t.Fatalf("lib/libharness.a is not an ar archive")
	}
	if err := requireNoDebugSections(library); err != nil {
		t.Fatal(err)
	}
	for _, symbol := range []string{
		"libharness_agent_new",
		"libharness_agent_run_turn",
		"libharness_agent_free",
		"libharness_string_free",
		"libharness_config_load",
		"libharness_config_resolve_path",
		"libharness_build_info",
		"libharness_session_run",
	} {
		if !bytes.Contains(library, []byte(symbol)) {
			t.Fatalf("lib/libharness.a missing symbol %s", symbol)
		}
	}
	manifest := string(entries["BUILD-INFO.txt"].data)
	lines := strings.Split(strings.TrimSuffix(manifest, "\n"), "\n")
	if len(lines) != 2 {
		t.Fatalf("BUILD-INFO.txt = %q, want two lines", manifest)
	}
	tagPattern := regexp.MustCompile(`^v[0-9]+\.[0-9]+\.[0-9]+$`)
	commitPattern := regexp.MustCompile(`^[0-9a-f]{40}$`)
	tag, ok := strings.CutPrefix(lines[0], "GIT_TAG=")
	if !ok || (tag != "unknown" && !tagPattern.MatchString(tag)) {
		t.Fatalf("BUILD-INFO.txt GIT_TAG line = %q", lines[0])
	}
	commit, ok := strings.CutPrefix(lines[1], "GIT_COMMIT=")
	if !ok || (commit != "unknown" && !commitPattern.MatchString(commit)) {
		t.Fatalf("BUILD-INFO.txt GIT_COMMIT line = %q", lines[1])
	}
	readme := string(entries["README.md"].data)
	for _, needle := range []string{
		"libharness_agent_new",
		"libharness_session_run",
		"libharness_config_load",
		"libharness_config_resolve_path",
		"libharness_build_info",
		"libharness-linux-aarch64-musl-vX.Y.Z.tar.gz",
		"aarch64-unknown-linux-musl",
		"-lharness",
	} {
		if !strings.Contains(readme, needle) {
			t.Fatalf("README.md missing %q", needle)
		}
	}
}

func requireNoDebugSections(archive []byte) error {
	const headerSize = 60
	var longNames []byte
	members := 0
	for pos := 8; pos+headerSize <= len(archive); {
		header := archive[pos : pos+headerSize]
		rawName := strings.TrimSpace(string(header[:16]))
		sizeText := strings.TrimSpace(string(header[48:58]))
		size, err := strconv.Atoi(sizeText)
		if err != nil {
			return fmt.Errorf("parse archive member size %q: %w", sizeText, err)
		}
		start := pos + headerSize
		end := start + size
		if end > len(archive) {
			return fmt.Errorf("truncated archive member %q", rawName)
		}
		body := archive[start:end]
		skip := false
		switch {
		case rawName == "//":
			longNames = body
			skip = true
		case rawName == "/" || strings.HasPrefix(rawName, "/SYM64/"):
			skip = true
		case rawName == "__.SYMDEF" || rawName == "__.SYMDEF SORTED":
			skip = true
		case strings.HasPrefix(rawName, "/") && len(rawName) > 1:
			offset, err := strconv.Atoi(rawName[1:])
			if err != nil || offset < 0 || offset >= len(longNames) {
				return fmt.Errorf("invalid archive long name %q", rawName)
			}
			remainder := longNames[offset:]
			terminator := bytes.IndexByte(remainder, '\n')
			if terminator < 0 {
				return fmt.Errorf("unterminated archive long name %q", rawName)
			}
			name := strings.TrimSuffix(string(remainder[:terminator]), "/")
			skip = name == "__.SYMDEF" || name == "__.SYMDEF SORTED"
		}
		if !skip {
			members++
			file, err := elf.NewFile(bytes.NewReader(body))
			if err != nil {
				return fmt.Errorf("parse archive member %q: %w", rawName, err)
			}
			for _, section := range file.Sections {
				if strings.HasPrefix(section.Name, ".debug") {
					return fmt.Errorf("archive member %q retains debug section %s", rawName, section.Name)
				}
			}
		}
		pos = end + size%2
	}
	if members == 0 {
		return errors.New("archive has no members")
	}
	return nil
}
