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

func TestLibmcpReleaseArchiveLayout(t *testing.T) {
	args := positionalArgs(os.Args[1:])
	if len(args) != 4 {
		t.Fatalf("expected archive, build info, library, and header inputs, got %v", args)
	}
	archivePath := resolveRunfile(t, args[0])
	inputPaths := map[string]string{
		"BUILD-INFO.txt":   resolveRunfile(t, args[1]),
		"lib/libmcp.a":     resolveRunfile(t, args[2]),
		"include/libmcp.h": resolveRunfile(t, args[3]),
	}
	entries := readArchive(t, archivePath)
	names := make([]string, 0, len(entries))
	for name := range entries {
		names = append(names, name)
	}
	sort.Strings(names)
	expected := []string{"BUILD-INFO.txt", "include/libmcp.h", "lib/libmcp.a"}
	if strings.Join(names, "\n") != strings.Join(expected, "\n") {
		t.Fatalf("archive entries = %v, want %v", names, expected)
	}
	for name, path := range inputPaths {
		requireFile(t, entries, name, readFile(t, path))
	}
	header := string(entries["include/libmcp.h"].data)
	for _, needle := range []string{
		"#ifndef LIBMCP_H",
		"libmcp_server_new",
		"libmcp_server_start",
		"libmcp_server_port",
		"libmcp_server_stop",
		"libmcp_server_publish_event",
		"libmcp_server_free",
		"libmcp_string_free",
	} {
		if !strings.Contains(header, needle) {
			t.Fatalf("include/libmcp.h missing %q", needle)
		}
	}
	if err := requireStaticAArch64Archive(entries["lib/libmcp.a"].data); err != nil {
		t.Fatal(err)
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
}

func requireStaticAArch64Archive(archive []byte) error {
	if !bytes.HasPrefix(archive, []byte("!<arch>\n")) {
		return errors.New("lib/libmcp.a is not an ar archive")
	}
	const headerSize = 60
	required := map[string]bool{
		"libmcp_server_new":           false,
		"libmcp_server_start":         false,
		"libmcp_server_port":          false,
		"libmcp_server_stop":          false,
		"libmcp_server_publish_event": false,
		"libmcp_server_free":          false,
		"libmcp_string_free":          false,
	}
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
			if file.Class != elf.ELFCLASS64 {
				return fmt.Errorf("archive member %q class = %v, want ELFCLASS64", rawName, file.Class)
			}
			if file.Machine != elf.EM_AARCH64 {
				return fmt.Errorf("archive member %q machine = %v, want EM_AARCH64", rawName, file.Machine)
			}
			if file.Type != elf.ET_REL {
				return fmt.Errorf("archive member %q type = %v, want ET_REL", rawName, file.Type)
			}
			for _, section := range file.Sections {
				if strings.HasPrefix(section.Name, ".debug") {
					return fmt.Errorf("archive member %q retains debug section %s", rawName, section.Name)
				}
			}
			symbols, err := file.Symbols()
			if err != nil {
				continue
			}
			for _, symbol := range symbols {
				if _, ok := required[symbol.Name]; ok {
					if symbol.Section != elf.SHN_UNDEF && elf.ST_BIND(symbol.Info) == elf.STB_GLOBAL {
						required[symbol.Name] = true
					}
				}
			}
		}
		pos = end + size%2
	}
	if members == 0 {
		return errors.New("archive has no members")
	}
	for name, found := range required {
		if !found {
			return fmt.Errorf("lib/libmcp.a missing defined global symbol %s", name)
		}
	}
	return nil
}
