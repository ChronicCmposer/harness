package main

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"
)

const libpythonLabel = "//third_party/cpython:libpython"

const queryExpression = `kind("rust_test|rust_binary|cc_test|cc_binary|go_test|go_binary", rdeps(//core/... + //tools/... + //deploy/... + //plugins/... + //third_party/cpython/..., //third_party/cpython:libpython))`

var allowedTargets = []string{
	"//core/harness_cli:e2e_test",
	"//core/harness_cli:harness_cli",
	"//core/harness_cli:session_test",
	"//core/tools/python_eval:python_eval_suite_test",
	"//third_party/cpython:libpython_smoke_test",
}

func main() {
	if err := run(os.Stdout, os.Stderr); err != nil {
		fmt.Fprintln(os.Stderr, "libpython_link:", err)
		os.Exit(1)
	}
}

func run(stdout, stderr io.Writer) error {
	root, err := findRepoRoot()
	if err != nil {
		return err
	}
	bazel, err := findBazel()
	if err != nil {
		return err
	}
	cmd := exec.Command(bazel, "query", "--output=label", queryExpression)
	cmd.Dir = root
	var out bytes.Buffer
	cmd.Stdout = &out
	cmd.Stderr = stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("bazel query failed: %w", err)
	}
	targets := parseQueryOutput(out.String())
	if len(targets) == 0 {
		return errors.New("bazel query returned no targets; refusing to pass an empty check")
	}
	unexpected := unexpectedTargets(targets, allowedTargets)
	if len(unexpected) != 0 {
		return fmt.Errorf(
			"new link target(s) transitively depend on %s, which statically links the large libpython 3.15 archive and adds a slow link action:\n  %s\nAllowed link targets:\n  %s\nFold new tests into an existing test binary instead, or update tools/lint/libpython_link/main.go with an explicit justification.",
			libpythonLabel,
			strings.Join(unexpected, "\n  "),
			strings.Join(allowedTargets, "\n  "),
		)
	}
	fmt.Fprintf(stdout, "libpython link guard: %d allowed target(s)\n", len(targets))
	return nil
}

func parseQueryOutput(output string) []string {
	seen := map[string]bool{}
	var targets []string
	for _, line := range strings.Split(output, "\n") {
		line = strings.TrimSpace(line)
		if !strings.HasPrefix(line, "//") || seen[line] {
			continue
		}
		seen[line] = true
		targets = append(targets, line)
	}
	sort.Strings(targets)
	return targets
}

func unexpectedTargets(targets, allowed []string) []string {
	allowedSet := map[string]bool{}
	for _, target := range allowed {
		allowedSet[target] = true
	}
	var unexpected []string
	for _, target := range targets {
		if !allowedSet[target] {
			unexpected = append(unexpected, target)
		}
	}
	sort.Strings(unexpected)
	return unexpected
}

func findBazel() (string, error) {
	for _, name := range []string{"bazel", "bazelisk"} {
		if path, err := exec.LookPath(name); err == nil {
			return path, nil
		}
	}
	return "", errors.New("cannot find bazel or bazelisk on PATH")
}

func findRepoRoot() (string, error) {
	if dir := os.Getenv("BUILD_WORKSPACE_DIRECTORY"); dir != "" && isRepoRoot(dir) {
		return filepath.Abs(dir)
	}
	cwd, err := os.Getwd()
	if err != nil {
		return "", fmt.Errorf("get working directory: %w", err)
	}
	for dir := cwd; ; {
		if isRepoRoot(dir) {
			return dir, nil
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			break
		}
		dir = parent
	}
	return "", errors.New("cannot locate the repository root (no MODULE.bazel above the working directory)")
}

func isRepoRoot(dir string) bool {
	_, err := os.Stat(filepath.Join(dir, "MODULE.bazel"))
	return err == nil
}
