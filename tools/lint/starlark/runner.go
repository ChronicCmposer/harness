package main

import (
	"bufio"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
)

const usage = `usage: lint_test_runner [--manifest <path>] [--root <dir>]

Reads a tab-separated manifest of <display>\t<verdict>\t<log> relative to root
and fails when any verdict is not exactly 0.
`

func main() { os.Exit(run(os.Args[1:], os.Stdout, os.Stderr)) }

type entry struct {
	display string
	verdict string
	log     string
}

// run returns 0 when every verdict is 0, 1 for lint failures, 2 for usage or
// malformed-manifest errors.
func run(args []string, stdout, stderr io.Writer) int {
	manifestPath, root, ok := parseArgs(args)
	if !ok {
		fmt.Fprint(stderr, usage)
		return 2
	}
	entries, err := readManifest(manifestPath)
	if err != nil {
		fmt.Fprintf(stderr, "lint_test_runner: %v\n", err)
		return 2
	}
	failed := false
	for _, e := range entries {
		if passed(filepath.Join(root, e.verdict)) {
			continue
		}
		fmt.Fprintf(stdout, "FAIL: %s\n", e.display)
		if log, err := os.ReadFile(filepath.Join(root, e.log)); err == nil {
			stdout.Write(log)
		}
		failed = true
	}
	if failed {
		return 1
	}
	return 0
}

// parseArgs resolves the manifest and root from flags and their environment
// defaults.
func parseArgs(args []string) (string, string, bool) {
	manifestPath := os.Getenv("STARLARK_LINT_MANIFEST")
	root := defaultRoot()
	for i := 0; i < len(args); i++ {
		switch args[i] {
		case "--manifest":
			if i+1 >= len(args) || args[i+1] == "" {
				return "", "", false
			}
			manifestPath = args[i+1]
			i++
		case "--root":
			if i+1 >= len(args) || args[i+1] == "" {
				return "", "", false
			}
			root = args[i+1]
			i++
		default:
			return "", "", false
		}
	}
	if manifestPath == "" {
		return "", "", false
	}
	if root == "" {
		root = "."
	}
	return manifestPath, root, true
}

func defaultRoot() string {
	srcdir := os.Getenv("TEST_SRCDIR")
	workspace := os.Getenv("TEST_WORKSPACE")
	if srcdir == "" || workspace == "" {
		return ""
	}
	return filepath.Join(srcdir, workspace)
}

// readManifest parses one tab-separated entry per non-empty line and rejects
// a manifest with no entries, because it would silently lint nothing.
func readManifest(path string) ([]entry, error) {
	file, err := os.Open(path)
	if err != nil {
		return nil, fmt.Errorf("open manifest: %w", err)
	}
	defer file.Close()
	var entries []entry
	scanner := bufio.NewScanner(file)
	lineNumber := 0
	for scanner.Scan() {
		lineNumber++
		line := scanner.Text()
		if line == "" {
			continue
		}
		fields := strings.Split(line, "\t")
		if len(fields) != 3 || fields[0] == "" || fields[1] == "" || fields[2] == "" {
			return nil, fmt.Errorf("%s:%d: malformed manifest entry", path, lineNumber)
		}
		entries = append(entries, entry{display: fields[0], verdict: fields[1], log: fields[2]})
	}
	if err := scanner.Err(); err != nil {
		return nil, fmt.Errorf("read manifest: %w", err)
	}
	if len(entries) == 0 {
		return nil, fmt.Errorf("empty manifest: %s has no entries", path)
	}
	return entries, nil
}

// passed reports whether the verdict file contains exactly "0". Missing or
// unreadable verdicts fail closed.
func passed(path string) bool {
	data, err := os.ReadFile(path)
	if err != nil {
		return false
	}
	return strings.TrimSpace(string(data)) == "0"
}
