package main

import (
	"bufio"
	"fmt"
	"io"
	"os"
	"regexp"
	"strconv"
	"strings"
)

const (
	placeholderVersion = "0.0.0"
	placeholderCommit  = "0000000000000000000000000000000000000000"
)

var releaseTagPattern = regexp.MustCompile(`^v([0-9]+)\.([0-9]+)\.([0-9]+)$`)

type options struct {
	statusPath string
	mode       string
	outputPath string
}

func main() {
	os.Exit(run(os.Args[1:], os.Stderr))
}

func run(args []string, stderr io.Writer) int {
	if err := execute(args); err != nil {
		fmt.Fprintln(stderr, "build_info_writer:", err)
		return 1
	}
	return 0
}

func execute(args []string) error {
	opts, err := parseArgs(args)
	if err != nil {
		return err
	}

	statuses, err := parseStatusFile(opts.statusPath)
	if err != nil {
		return err
	}

	var output string
	switch opts.mode {
	case "manifest":
		output = renderManifest(statuses)
	case "rust":
		output = renderRust(statuses)
	}
	if err := os.WriteFile(opts.outputPath, []byte(output), 0o644); err != nil {
		return fmt.Errorf("write %s: %w", opts.outputPath, err)
	}
	return nil
}

func parseArgs(args []string) (options, error) {
	switch len(args) {
	case 2:
		return options{
			statusPath: args[0],
			mode:       "manifest",
			outputPath: args[1],
		}, nil
	case 3:
		if args[1] != "manifest" && args[1] != "rust" {
			return options{}, fmt.Errorf(
				"unknown mode %q (expected manifest or rust): usage: build_info_writer <stable-status.txt> <output> or build_info_writer <stable-status.txt> <mode> <output>",
				args[1],
			)
		}
		return options{
			statusPath: args[0],
			mode:       args[1],
			outputPath: args[2],
		}, nil
	default:
		return options{}, fmt.Errorf(
			"expected 2 or 3 arguments: usage: build_info_writer <stable-status.txt> <output> or build_info_writer <stable-status.txt> <mode> <output>",
		)
	}
}

func renderManifest(statuses map[string]string) string {
	tag := nonEmptyOr(statuses["STABLE_GIT_TAG"], "unknown")
	commit := nonEmptyOr(statuses["STABLE_GIT_COMMIT"], "unknown")
	return fmt.Sprintf("GIT_TAG=%s\nGIT_COMMIT=%s\n", tag, commit)
}

func renderRust(statuses map[string]string) string {
	version := placeholderVersion
	if match := releaseTagPattern.FindStringSubmatch(statuses["STABLE_GIT_TAG"]); match != nil {
		version = match[1] + "." + match[2] + "." + match[3]
	}
	commit := nonEmptyOr(statuses["STABLE_GIT_COMMIT"], placeholderCommit)
	return fmt.Sprintf(
		"pub const VERSION: &str = %s;\npub const COMMIT: &str = %s;\n",
		strconv.Quote(version),
		strconv.Quote(commit),
	)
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
