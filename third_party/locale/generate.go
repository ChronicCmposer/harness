package main

import (
	"compress/gzip"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

func main() {
	if err := run(os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "locale_gen:", err)
		os.Exit(1)
	}
}

func run(args []string) error {
	if len(args) != 6 {
		return errors.New("usage: locale_gen <localedef> <loader> <libdir> <locales-dir> <charmap-gz> <output>")
	}
	localedef, loader, libDir, localesDir, charmapGz, output := args[0], args[1], args[2], args[3], args[4], args[5]
	for _, path := range []*string{
		&localedef,
		&loader,
		&libDir,
		&localesDir,
		&charmapGz,
		&output,
	} {
		absolute, err := filepath.Abs(*path)
		if err != nil {
			return fmt.Errorf("resolve %s: %w", *path, err)
		}
		*path = absolute
	}

	tempDir, err := os.MkdirTemp("", "locale-gen-")
	if err != nil {
		return fmt.Errorf("create temporary directory: %w", err)
	}
	defer os.RemoveAll(tempDir)

	archiveDir := filepath.Join(tempDir, "usr", "lib", "locale")
	if err := os.MkdirAll(archiveDir, 0o755); err != nil {
		return fmt.Errorf("create archive directory: %w", err)
	}
	charmapPath := filepath.Join(tempDir, "UTF-8.charmap")
	if err := decompressGzip(charmapGz, charmapPath); err != nil {
		return fmt.Errorf("decompress charmap: %w", err)
	}

	cmd := exec.Command(
		loader,
		"--library-path",
		libDir,
		localedef,
		"--prefix="+tempDir,
		"-i",
		"en_US",
		"-f",
		charmapPath,
		"en_US.UTF-8",
	)
	cmd.Dir = localesDir
	cmd.Env = []string{
		"LC_ALL=C",
		"LANG=C",
		"PATH=/usr/bin:/bin",
	}
	if output, err := cmd.CombinedOutput(); err != nil {
		return fmt.Errorf("localedef failed: %w: %s", err, strings.TrimSpace(string(output)))
	}

	archive, err := os.ReadFile(filepath.Join(archiveDir, "locale-archive"))
	if err != nil {
		return fmt.Errorf("read generated locale archive: %w", err)
	}
	if len(archive) == 0 {
		return errors.New("localedef produced an empty locale archive")
	}
	if err := os.WriteFile(output, archive, 0o644); err != nil {
		return fmt.Errorf("write %s: %w", output, err)
	}
	return nil
}

func decompressGzip(inputPath, outputPath string) error {
	input, err := os.Open(inputPath)
	if err != nil {
		return err
	}
	defer input.Close()

	reader, err := gzip.NewReader(input)
	if err != nil {
		return err
	}
	defer reader.Close()

	output, err := os.Create(outputPath)
	if err != nil {
		return err
	}
	if _, err := io.Copy(output, reader); err != nil {
		output.Close()
		return err
	}
	return output.Close()
}
