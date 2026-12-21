package main

import (
	"flag"
	"fmt"
	"io"
	"os"
)

func run(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("opencode_deps", flag.ContinueOnError)
	flags.SetOutput(stderr)
	sourcePath := flags.String("source", "", "path to the OpenCode v2.6.6 source directory or tar.gz archive")
	outputPath := flags.String("out", "", "path to write npm.lock.json (defaults to stdout)")
	validatePath := flags.String("validate", "", "validate an existing npm.lock.json without network access")
	if err := flags.Parse(args); err != nil {
		return 2
	}
	if flags.NArg() != 0 {
		fmt.Fprintf(stderr, "unexpected arguments: %v\n", flags.Args())
		return 2
	}
	if *validatePath != "" {
		data, err := os.ReadFile(*validatePath)
		if err != nil {
			fmt.Fprintln(stderr, err)
			return 1
		}
		if err := ValidateJSON(data); err != nil {
			fmt.Fprintln(stderr, err)
			return 1
		}
		return 0
	}
	if *sourcePath == "" {
		fmt.Fprintln(stderr, "--source is required")
		return 2
	}
	manifest, err := GenerateFromPath(*sourcePath)
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	output, err := MarshalManifest(manifest)
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	if *outputPath == "" {
		if _, err := stdout.Write(output); err != nil {
			fmt.Fprintln(stderr, err)
			return 1
		}
		return 0
	}
	if err := os.WriteFile(*outputPath, output, 0o660); err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	return 0
}

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}
