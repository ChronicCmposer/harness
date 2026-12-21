package main

import (
	"archive/tar"
	"compress/gzip"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"
)

func normalizeArchivePath(name string) (string, error) {
	cleaned := path.Clean(strings.TrimPrefix(name, "./"))
	if cleaned == "." || cleaned == "" {
		return "", fmt.Errorf("empty archive member path %q", name)
	}
	if strings.HasPrefix(cleaned, "/") || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("unsafe archive member path %q", name)
	}
	return cleaned, nil
}

func normalizeStripPrefix(prefix string) (string, error) {
	prefix = strings.Trim(strings.TrimSpace(prefix), "/")
	if prefix == "" {
		return "", nil
	}
	cleaned, err := normalizeArchivePath(prefix)
	if err != nil {
		return "", fmt.Errorf("unsafe strip prefix %q: %w", prefix, err)
	}
	return cleaned, nil
}

func matchesInclude(include, name string) bool {
	if strings.HasSuffix(include, "/") {
		base := strings.TrimSuffix(include, "/")
		return name == base || strings.HasPrefix(name, include)
	}
	return name == include
}

func extract(archivePath, outputDir, stripPrefix string, includes []string) error {
	prefix, err := normalizeStripPrefix(stripPrefix)
	if err != nil {
		return err
	}
	normalizedIncludes := make([]string, len(includes))
	for i, include := range includes {
		raw := include
		trimmed := strings.TrimSuffix(include, "/")
		if trimmed == "" {
			return fmt.Errorf("invalid include pattern %q", raw)
		}
		cleaned, err := normalizeArchivePath(trimmed)
		if err != nil {
			return fmt.Errorf("unsafe include pattern %q: %w", raw, err)
		}
		if strings.HasSuffix(include, "/") {
			cleaned += "/"
		}
		normalizedIncludes[i] = cleaned
	}
	matchedIncludes := make([]bool, len(normalizedIncludes))
	extractedFiles := 0

	file, err := os.Open(archivePath)
	if err != nil {
		return fmt.Errorf("open archive %s: %w", archivePath, err)
	}
	defer file.Close()
	gz, err := gzip.NewReader(file)
	if err != nil {
		return fmt.Errorf("open gzip stream %s: %w", archivePath, err)
	}
	defer gz.Close()
	tr := tar.NewReader(gz)
	if err := os.MkdirAll(outputDir, 0o755); err != nil {
		return fmt.Errorf("create output directory %s: %w", outputDir, err)
	}

	for {
		header, err := tr.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return fmt.Errorf("read tar header from %s: %w", archivePath, err)
		}
		name, err := normalizeArchivePath(header.Name)
		if err != nil {
			return fmt.Errorf("archive %s: %w", archivePath, err)
		}
		if prefix != "" {
			if name == prefix {
				continue
			}
			if !strings.HasPrefix(name, prefix+"/") {
				continue
			}
		}
		selected := len(normalizedIncludes) == 0
		for i, include := range normalizedIncludes {
			if matchesInclude(include, name) {
				selected = true
				matchedIncludes[i] = true
			}
		}
		if !selected {
			continue
		}
		relative := name
		if prefix != "" {
			relative = strings.TrimPrefix(name, prefix+"/")
		}
		destination := filepath.Join(outputDir, filepath.FromSlash(relative))
		if destination != outputDir && !strings.HasPrefix(destination, outputDir+string(os.PathSeparator)) {
			return fmt.Errorf("archive member %q escapes output directory %s", header.Name, outputDir)
		}

		switch header.Typeflag {
		case tar.TypeDir:
			if err := os.MkdirAll(destination, 0o755); err != nil {
				return fmt.Errorf("create directory %s: %w", destination, err)
			}
		case tar.TypeReg, tar.TypeRegA:
			if err := os.MkdirAll(filepath.Dir(destination), 0o755); err != nil {
				return fmt.Errorf("create parent directory for %s: %w", destination, err)
			}
			mode := header.FileInfo().Mode().Perm()
			if mode == 0 {
				mode = 0o644
			}
			out, err := os.OpenFile(destination, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, mode)
			if err != nil {
				return fmt.Errorf("create file %s: %w", destination, err)
			}
			if _, err := io.Copy(out, tr); err != nil {
				out.Close()
				return fmt.Errorf("extract %s: %w", header.Name, err)
			}
			if err := out.Close(); err != nil {
				return fmt.Errorf("close %s: %w", destination, err)
			}
			if err := os.Chmod(destination, mode); err != nil {
				return fmt.Errorf("set mode on %s: %w", destination, err)
			}
			extractedFiles++
		default:
			return fmt.Errorf("archive member %q has unsupported tar type %d", header.Name, header.Typeflag)
		}
	}
	for i, matched := range matchedIncludes {
		if !matched {
			return fmt.Errorf("include pattern %q did not match any archive member in %s", includes[i], archivePath)
		}
	}
	if extractedFiles == 0 {
		return fmt.Errorf("archive %s produced no regular files", archivePath)
	}
	return nil
}

func main() {
	if len(os.Args) < 4 {
		fmt.Fprintln(os.Stderr, "usage: tar_extract <archive.tgz> <output-dir> <strip-prefix> [include...]")
		os.Exit(2)
	}
	if err := extract(os.Args[1], os.Args[2], os.Args[3], os.Args[4:]); err != nil {
		fmt.Fprintln(os.Stderr, "tar_extract:", err)
		os.Exit(1)
	}
}
