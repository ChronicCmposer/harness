// Command build_info_writer converts Bazel's stable-status.txt into the
// deployment provenance manifest (BUILD-INFO.txt).
package main

import (
	"bufio"
	"fmt"
	"os"
	"strings"
)

func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, "build_info_writer:", err)
		os.Exit(1)
	}
}

func run() error {
	if len(os.Args) != 3 {
		return fmt.Errorf("usage: build_info_writer <stable-status.txt> <output>")
	}
	statusPath := os.Args[1]
	outputPath := os.Args[2]

	statuses, err := parseStatusFile(statusPath)
	if err != nil {
		return err
	}

	tag := nonEmptyOr(statuses["STABLE_GIT_TAG"], "unknown")
	commit := nonEmptyOr(statuses["STABLE_GIT_COMMIT"], "unknown")

	manifest := fmt.Sprintf("GIT_TAG=%s\nGIT_COMMIT=%s\n", tag, commit)
	if err := os.WriteFile(outputPath, []byte(manifest), 0o644); err != nil {
		return fmt.Errorf("write %s: %w", outputPath, err)
	}
	return nil
}

func parseStatusFile(path string) (map[string]string, error) {
	file, err := os.Open(path)
	if err != nil {
		return nil, fmt.Errorf("open %s: %w", path, err)
	}
	defer file.Close()

	statuses := make(map[string]string)
	scanner := bufio.NewScanner(file)
	for scanner.Scan() {
		line := scanner.Text()
		if line == "" {
			continue
		}
		key, value, found := strings.Cut(line, " ")
		if !found {
			continue
		}
		statuses[key] = value
	}
	if err := scanner.Err(); err != nil {
		return nil, fmt.Errorf("read %s: %w", path, err)
	}
	return statuses, nil
}

func nonEmptyOr(value, fallback string) string {
	if value == "" {
		return fallback
	}
	return value
}
