// Command verify runs the canonical repository gate from the workspace root:
//
//	bazel build //...
//	bazel test //third_party/... //core/... //tools/...
//
// The first failing command stops the run and its exit status is propagated.
//
// It replaces the former tools/verify.sh. The repository root is resolved
// robustly: bazel run sets BUILD_WORKSPACE_DIRECTORY, an installed binary can
// be run from any subdirectory (walk up to MODULE.bazel), and a git checkout
// is the final fallback.
package main

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
)

type step struct {
	description string
	args        []string
}

func main() {
	if err := run(os.Stdout, os.Stderr); err != nil {
		fmt.Fprintln(os.Stderr, "verify:", err)
		os.Exit(exitCode(err))
	}
}

func run(stdout, stderr *os.File) error {
	root, err := findRepoRoot()
	if err != nil {
		return err
	}
	bazel, err := findBazel()
	if err != nil {
		return err
	}

	steps := []step{
		{"libpython link guard", []string{"run", "//tools/lint/libpython_link:check"}},
		{"build", []string{"build", "//..."}},
		{"test", []string{"test", "//third_party/...", "//core/...", "//tools/..."}},
	}
	for _, step := range steps {
		cmd := exec.Command(bazel, step.args...)
		cmd.Dir = root
		cmd.Stdin = os.Stdin
		cmd.Stdout = stdout
		cmd.Stderr = stderr
		if err := cmd.Run(); err != nil {
			return fmt.Errorf("bazel %s failed: %w", step.description, err)
		}
	}
	return nil
}

// exitCode propagates a child process's status, falling back to 1 for errors
// that did not come from an executed command (for example, no repository root).
func exitCode(err error) int {
	var exitErr *exec.ExitError
	if errors.As(err, &exitErr) {
		if code := exitErr.ExitCode(); code >= 0 {
			return code
		}
	}
	return 1
}

// findBazel prefers the bazel launcher on PATH and falls back to bazelisk.
func findBazel() (string, error) {
	for _, name := range []string{"bazel", "bazelisk"} {
		if path, err := exec.LookPath(name); err == nil {
			return path, nil
		}
	}
	return "", errors.New("cannot find bazel or bazelisk on PATH")
}

// findRepoRoot resolves the Bazel workspace root without relying on the
// current working directory when Bazel supplies a better answer at the
// boundary.
func findRepoRoot() (string, error) {
	if dir := os.Getenv("BUILD_WORKSPACE_DIRECTORY"); dir != "" && isRepoRoot(dir) {
		return filepath.Abs(dir)
	}

	cwd, err := os.Getwd()
	if err != nil {
		return "", fmt.Errorf("get working directory: %w", err)
	}
	if root, ok := walkToRepoRoot(cwd); ok {
		return root, nil
	}

	// Last resort: ask git. This preserves the old verify.sh behavior when the
	// binary is launched from somewhere else inside the checkout.
	out, err := exec.Command("git", "rev-parse", "--show-toplevel").Output()
	if err != nil {
		return "", errors.New("cannot locate the repository root: no BUILD_WORKSPACE_DIRECTORY, no MODULE.bazel above the working directory, and git rev-parse failed")
	}
	root := stringWithoutTrailingNewline(string(out))
	if !isRepoRoot(root) {
		return "", fmt.Errorf("%s is not a Bazel workspace root (no MODULE.bazel)", root)
	}
	return root, nil
}

func walkToRepoRoot(dir string) (string, bool) {
	for {
		if isRepoRoot(dir) {
			return dir, true
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			return "", false
		}
		dir = parent
	}
}

func isRepoRoot(dir string) bool {
	_, err := os.Stat(filepath.Join(dir, "MODULE.bazel"))
	return err == nil
}

func stringWithoutTrailingNewline(s string) string {
	for len(s) > 0 && (s[len(s)-1] == '\n' || s[len(s)-1] == '\r') {
		s = s[:len(s)-1]
	}
	return s
}
