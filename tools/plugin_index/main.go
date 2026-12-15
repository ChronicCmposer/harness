package main

import (
	"archive/tar"
	"compress/gzip"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"
)

type pluginEntry struct {
	Name    string   `json:"name"`
	Archive string   `json:"archive"`
	SHA256  string   `json:"sha256"`
	Paths   []string `json:"paths"`
}

type indexFile struct {
	Plugins []pluginEntry `json:"plugins"`
}

func archiveSHA256(archive string) (string, error) {
	file, err := os.Open(archive)
	if err != nil {
		return "", err
	}
	defer file.Close()
	hasher := sha256.New()
	if _, err := io.Copy(hasher, file); err != nil {
		return "", err
	}
	return hex.EncodeToString(hasher.Sum(nil)), nil
}

func cleanArchivePath(raw string) (string, error) {
	cleaned := path.Clean(strings.ReplaceAll(raw, "\\", "/"))
	if cleaned == "." || cleaned == "" || strings.HasPrefix(cleaned, "/") || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("unsafe archive path %q", raw)
	}
	return cleaned, nil
}

func archivePaths(archive string) ([]string, error) {
	file, err := os.Open(archive)
	if err != nil {
		return nil, err
	}
	defer file.Close()
	decoder, err := gzip.NewReader(file)
	if err != nil {
		return nil, err
	}
	defer decoder.Close()
	reader := tar.NewReader(decoder)
	var paths []string
	for {
		header, err := reader.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return nil, err
		}
		if header.Typeflag == tar.TypeDir {
			continue
		}
		cleaned, err := cleanArchivePath(header.Name)
		if err != nil {
			return nil, err
		}
		paths = append(paths, cleaned)
	}
	sort.Strings(paths)
	return paths, nil
}

func buildIndex(specs []string) (indexFile, error) {
	index := indexFile{Plugins: []pluginEntry{}}
	seen := map[string]bool{}
	for _, spec := range specs {
		name, rest, ok := strings.Cut(spec, "=")
		if !ok || name == "" || rest == "" {
			return indexFile{}, fmt.Errorf("expected NAME=ARCHIVE, got %q", spec)
		}
		archiveName, archive, explicit := strings.Cut(rest, "=")
		if !explicit {
			archive = rest
			archiveName = filepath.Base(archive)
		}
		if archiveName == "" || archive == "" {
			return indexFile{}, fmt.Errorf("expected NAME=ARCHIVE, got %q", spec)
		}
		cleanedArchive, err := cleanArchivePath(archiveName)
		if err != nil {
			return indexFile{}, err
		}
		if seen[name] {
			return indexFile{}, fmt.Errorf("duplicate plugin name %q", name)
		}
		seen[name] = true
		sha, err := archiveSHA256(archive)
		if err != nil {
			return indexFile{}, fmt.Errorf("hash %s: %w", archive, err)
		}
		paths, err := archivePaths(archive)
		if err != nil {
			return indexFile{}, fmt.Errorf("read %s: %w", archive, err)
		}
		index.Plugins = append(index.Plugins, pluginEntry{
			Name:    name,
			Archive: cleanedArchive,
			SHA256:  sha,
			Paths:   paths,
		})
	}
	sort.Slice(index.Plugins, func(i, j int) bool {
		return index.Plugins[i].Name < index.Plugins[j].Name
	})
	return index, nil
}

func run(args []string, stdout io.Writer) error {
	flags := flag.NewFlagSet("plugin_index", flag.ContinueOnError)
	flags.SetOutput(io.Discard)
	out := flags.String("out", "", "output index path")
	if err := flags.Parse(args); err != nil {
		return err
	}
	if *out == "" {
		return errors.New("missing -out")
	}
	index, err := buildIndex(flags.Args())
	if err != nil {
		return err
	}
	data, err := json.MarshalIndent(index, "", "  ")
	if err != nil {
		return err
	}
	data = append(data, '\n')
	if err := os.WriteFile(*out, data, 0o644); err != nil {
		return err
	}
	_, _ = stdout.Write(data)
	return nil
}

func main() {
	if err := run(os.Args[1:], os.Stdout); err != nil {
		fmt.Fprintln(os.Stderr, "plugin_index:", err)
		os.Exit(1)
	}
}
