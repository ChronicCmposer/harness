package main

import (
	"flag"
	"fmt"
	"io"
	"os"
)

const usage = "usage: opencode_build_tool <build|smoke> [flags]"

func run(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprintln(stderr, usage)
		return 2
	}
	switch args[0] {
	case "build":
		return runBuild(args[1:], stdout, stderr)
	case "smoke":
		return runSmoke(args[1:], stdout, stderr)
	default:
		fmt.Fprintf(stderr, "unknown subcommand %q\n%s\n", args[0], usage)
		return 2
	}
}

func runBuild(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("build", flag.ContinueOnError)
	flags.SetOutput(stderr)
	sourceManifest := flags.String("source-manifest", "", "path to the source input manifest")
	overlayManifest := flags.String("overlay-manifest", "", "path to the overlay input manifest")
	tarballs := flags.String("tarballs", "", "directory containing pinned npm tarballs")
	npmManifest := flags.String("npm-manifest", "", "path to npm.lock.json")
	assembler := flags.String("assembler", "", "path to the offline node_modules assembler")
	bun := flags.String("bun", "", "path to the pinned Bun executable")
	out := flags.String("out", "", "path to write the compiled binary")
	expectVersion := flags.String("expect-version", "", "expected OpenCode version")
	target := flags.String("target", "", "expected OpenCode build target")
	if err := flags.Parse(args); err != nil {
		return 2
	}
	if flags.NArg() != 0 {
		fmt.Fprintf(stderr, "unexpected arguments: %v\n", flags.Args())
		return 2
	}
	err := Build(BuildOptions{
		SourceManifestPath:  *sourceManifest,
		OverlayManifestPath: *overlayManifest,
		TarballsDir:         *tarballs,
		NpmManifestPath:     *npmManifest,
		AssemblerPath:       *assembler,
		BunPath:             *bun,
		OutPath:             *out,
		ExpectVersion:       *expectVersion,
		Target:              *target,
	})
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	fmt.Fprintln(stdout, "built OpenCode from pinned source")
	return 0
}

func runSmoke(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("smoke", flag.ContinueOnError)
	flags.SetOutput(stderr)
	binary := flags.String("binary", "", "path to the source-built opencode binary")
	expectVersion := flags.String("expect-version", "", "expected OpenCode version")
	expectBunVersion := flags.String("expect-bun-version", "", "expected Bun version under BUN_BE_BUN=1")
	report := flags.String("report", "", "path to write the smoke report")
	if err := flags.Parse(args); err != nil {
		return 2
	}
	if flags.NArg() != 0 {
		fmt.Fprintf(stderr, "unexpected arguments: %v\n", flags.Args())
		return 2
	}
	err := Smoke(SmokeOptions{
		BinaryPath:       *binary,
		ExpectVersion:    *expectVersion,
		ExpectBunVersion: *expectBunVersion,
		ReportPath:       *report,
	})
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	fmt.Fprintln(stdout, "smoke test passed")
	return 0
}

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}
