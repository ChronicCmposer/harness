package main

import (
	"archive/zip"
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"
)

const (
	fixedDosDate = 0x0021
	fixedDosTime = 0x0000
	fixedMode    = 0o644
)

var requiredEntries = []string{
	"ast.py",
	"codecs.py",
	"encodings/__init__.py",
	"encodings/utf_8.py",
	"genericpath.py",
	"importlib/__init__.py",
	"importlib/_bootstrap.py",
	"importlib/_bootstrap_external.py",
	"io.py",
	"json/__init__.py",
	"json/decoder.py",
	"json/encoder.py",
	"linecache.py",
	"os.py",
	"posixpath.py",
	"re/__init__.py",
	"stat.py",
	"traceback.py",
	"types.py",
	"warnings.py",
}

var deniedEntries = []string{
	"_compat_pickle.py",
	"marshal.py",
	"math.py",
	"pickle.py",
	"pickletools.py",
	"shelve.py",
	"zipimport.py",
}

var deniedPrefixes = []string{
	"config-",
	"ctypes/",
	"lib-dynload/",
	"multiprocessing/",
}

type Entry struct {
	Rel string
	Src string
}

type ArchiveInfo struct {
	Entries int
	Names   []string
	SHA256  string
}

func isDeniedPath(rel string) bool {
	for _, denied := range deniedEntries {
		if rel == denied {
			return true
		}
	}
	for _, prefix := range deniedPrefixes {
		if strings.HasPrefix(rel, prefix) {
			return true
		}
	}
	for _, part := range strings.Split(rel, "/") {
		if part == "__pycache__" || strings.HasSuffix(part, ".pyc") {
			return true
		}
	}
	return false
}

func ShouldInclude(rel string) bool {
	if !strings.HasSuffix(rel, ".py") {
		return false
	}
	return !isDeniedPath(rel)
}

func validateArchiveName(name string) error {
	if name == "" || strings.HasPrefix(name, "/") || strings.Contains(name, "\\") || strings.ContainsRune(name, 0) {
		return fmt.Errorf("unsafe archive path %q", name)
	}
	if path.Clean(name) != name || name == "." || name == ".." || strings.HasPrefix(name, "../") {
		return fmt.Errorf("unsafe archive path %q", name)
	}
	return nil
}

func normalizeEntries(entries []Entry) ([]Entry, error) {
	seen := make(map[string]bool, len(entries))
	included := make([]Entry, 0, len(entries))
	for _, entry := range entries {
		if err := validateArchiveName(entry.Rel); err != nil {
			return nil, err
		}
		if seen[entry.Rel] {
			return nil, fmt.Errorf("duplicate input path %q", entry.Rel)
		}
		seen[entry.Rel] = true
		if ShouldInclude(entry.Rel) {
			included = append(included, entry)
		}
	}
	if len(included) == 0 {
		return nil, errors.New("no archive entries selected")
	}
	sort.Slice(included, func(i, j int) bool {
		return included[i].Rel < included[j].Rel
	})
	return included, nil
}

func Pack(entries []Entry, outputPath string) error {
	normalized, err := normalizeEntries(entries)
	if err != nil {
		return err
	}
	out, err := os.Create(outputPath)
	if err != nil {
		return fmt.Errorf("create %s: %w", outputPath, err)
	}
	zw := zip.NewWriter(out)
	for _, entry := range normalized {
		data, err := os.ReadFile(entry.Src)
		if err != nil {
			zw.Close()
			out.Close()
			return fmt.Errorf("read %s: %w", entry.Src, err)
		}
		header := &zip.FileHeader{
			Name:         entry.Rel,
			Method:       zip.Deflate,
			ModifiedDate: fixedDosDate,
			ModifiedTime: fixedDosTime,
		}
		header.SetMode(fixedMode)
		writer, err := zw.CreateHeader(header)
		if err != nil {
			zw.Close()
			out.Close()
			return fmt.Errorf("create entry %s: %w", entry.Rel, err)
		}
		if _, err := writer.Write(data); err != nil {
			zw.Close()
			out.Close()
			return fmt.Errorf("write entry %s: %w", entry.Rel, err)
		}
	}
	if err := zw.Close(); err != nil {
		out.Close()
		return fmt.Errorf("close zip %s: %w", outputPath, err)
	}
	if err := out.Close(); err != nil {
		return fmt.Errorf("close %s: %w", outputPath, err)
	}
	return nil
}

func fileSHA256(path string) (string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return "", err
	}
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:]), nil
}

func Inspect(archivePath string) (*ArchiveInfo, error) {
	reader, err := zip.OpenReader(archivePath)
	if err != nil {
		return nil, fmt.Errorf("open zip %s: %w", archivePath, err)
	}
	defer reader.Close()
	if len(reader.File) == 0 {
		return nil, fmt.Errorf("%s: archive is empty", archivePath)
	}
	seen := make(map[string]bool, len(reader.File))
	names := make([]string, 0, len(reader.File))
	previous := ""
	for _, file := range reader.File {
		if err := validateArchiveName(file.Name); err != nil {
			return nil, fmt.Errorf("%s: %w", archivePath, err)
		}
		if seen[file.Name] {
			return nil, fmt.Errorf("%s: duplicate entry %q", archivePath, file.Name)
		}
		seen[file.Name] = true
		if previous != "" && file.Name <= previous {
			return nil, fmt.Errorf("%s: entries are not in deterministic sorted order at %q", archivePath, file.Name)
		}
		previous = file.Name
		if strings.HasSuffix(file.Name, "/") || file.FileInfo().IsDir() {
			return nil, fmt.Errorf("%s: unexpected directory entry %q", archivePath, file.Name)
		}
		if !file.Mode().IsRegular() || file.Mode().Perm() != fixedMode {
			return nil, fmt.Errorf("%s: entry %q has mode %v, want regular 0644", archivePath, file.Name, file.Mode())
		}
		if file.ModifiedDate != fixedDosDate || file.ModifiedTime != fixedDosTime {
			return nil, fmt.Errorf("%s: entry %q has non-fixed timestamp", archivePath, file.Name)
		}
		if len(file.Extra) != 0 {
			return nil, fmt.Errorf("%s: entry %q has unexpected extra fields", archivePath, file.Name)
		}
		if file.Method != zip.Deflate {
			return nil, fmt.Errorf("%s: entry %q uses compression method %d, want deflate", archivePath, file.Name, file.Method)
		}
		if file.Flags&0x1 != 0 {
			return nil, fmt.Errorf("%s: entry %q is encrypted", archivePath, file.Name)
		}
		if !ShouldInclude(file.Name) {
			return nil, fmt.Errorf("%s: entry %q violates the archive content policy", archivePath, file.Name)
		}
		rc, err := file.Open()
		if err != nil {
			return nil, fmt.Errorf("%s: open entry %q: %w", archivePath, file.Name, err)
		}
		if _, err := io.Copy(io.Discard, rc); err != nil {
			rc.Close()
			return nil, fmt.Errorf("%s: read entry %q: %w", archivePath, file.Name, err)
		}
		if err := rc.Close(); err != nil {
			return nil, fmt.Errorf("%s: close entry %q: %w", archivePath, file.Name, err)
		}
		names = append(names, file.Name)
	}
	digest, err := fileSHA256(archivePath)
	if err != nil {
		return nil, fmt.Errorf("hash %s: %w", archivePath, err)
	}
	return &ArchiveInfo{Entries: len(names), Names: names, SHA256: digest}, nil
}

func Verify(archivePath, rebuildPath string) (*ArchiveInfo, error) {
	info, err := Inspect(archivePath)
	if err != nil {
		return nil, err
	}
	present := make(map[string]bool, len(info.Names))
	for _, name := range info.Names {
		present[name] = true
	}
	for _, required := range requiredEntries {
		if !present[required] {
			return nil, fmt.Errorf("%s: missing required entry %q", archivePath, required)
		}
	}
	for _, denied := range deniedEntries {
		if present[denied] {
			return nil, fmt.Errorf("%s: forbidden entry %q is present", archivePath, denied)
		}
	}
	for _, prefix := range deniedPrefixes {
		for _, name := range info.Names {
			if strings.HasPrefix(name, prefix) {
				return nil, fmt.Errorf("%s: forbidden entry %q is present", archivePath, name)
			}
		}
	}
	if rebuildPath == "" {
		return info, nil
	}
	original, err := os.ReadFile(archivePath)
	if err != nil {
		return nil, fmt.Errorf("read %s: %w", archivePath, err)
	}
	rebuild, err := os.ReadFile(rebuildPath)
	if err != nil {
		return nil, fmt.Errorf("read %s: %w", rebuildPath, err)
	}
	if !bytes.Equal(original, rebuild) {
		rebuildDigest, err := fileSHA256(rebuildPath)
		if err != nil {
			return nil, fmt.Errorf("hash %s: %w", rebuildPath, err)
		}
		return nil, fmt.Errorf("archive rebuild is not deterministic: %s=%s %s=%s", archivePath, info.SHA256, rebuildPath, rebuildDigest)
	}
	return info, nil
}

func resolvePath(value string) string {
	if filepath.IsAbs(value) {
		return value
	}
	if _, err := os.Stat(value); err == nil {
		return value
	}
	testSrcDir := os.Getenv("TEST_SRCDIR")
	testWorkspace := os.Getenv("TEST_WORKSPACE")
	if testSrcDir != "" && testWorkspace != "" {
		candidate := filepath.Join(testSrcDir, testWorkspace, value)
		if _, err := os.Stat(candidate); err == nil {
			return candidate
		}
	}
	if testSrcDir != "" {
		candidate := filepath.Join(testSrcDir, value)
		if _, err := os.Stat(candidate); err == nil {
			return candidate
		}
	}
	return value
}

func usage() {
	fmt.Fprintln(os.Stderr, "usage: stdlib_archive pack <output.zip> <rel> <path>... | verify <archive.zip> [rebuild.zip]")
}

func main() {
	if len(os.Args) < 2 {
		if os.Getenv("STDLIB_ARCHIVE") == "" {
			usage()
			os.Exit(2)
		}
		os.Args = append(os.Args, "verify")
	}
	switch os.Args[1] {
	case "pack":
		rest := os.Args[2:]
		if len(rest) < 3 || (len(rest)-1)%2 != 0 {
			usage()
			os.Exit(2)
		}
		entries := make([]Entry, 0, (len(rest)-1)/2)
		for index := 1; index < len(rest); index += 2 {
			entries = append(entries, Entry{Rel: rest[index], Src: rest[index+1]})
		}
		if err := Pack(entries, rest[0]); err != nil {
			fmt.Fprintln(os.Stderr, "stdlib_archive:", err)
			os.Exit(1)
		}
	case "verify":
		archiveArg := os.Getenv("STDLIB_ARCHIVE")
		rebuildArg := os.Getenv("STDLIB_ARCHIVE_REBUILD")
		if len(os.Args) == 3 || len(os.Args) == 4 {
			archiveArg = os.Args[2]
			rebuildArg = ""
			if len(os.Args) == 4 {
				rebuildArg = os.Args[3]
			}
		} else if len(os.Args) != 2 {
			usage()
			os.Exit(2)
		}
		if archiveArg == "" {
			usage()
			os.Exit(2)
		}
		archivePath := resolvePath(archiveArg)
		rebuildPath := ""
		if rebuildArg != "" {
			rebuildPath = resolvePath(rebuildArg)
		}
		info, err := Verify(archivePath, rebuildPath)
		if err != nil {
			fmt.Fprintln(os.Stderr, "stdlib_archive:", err)
			os.Exit(1)
		}
		fmt.Printf("stdlib archive verified: %d entries sha256=%s\n", info.Entries, info.SHA256)
	default:
		usage()
		os.Exit(2)
	}
}
