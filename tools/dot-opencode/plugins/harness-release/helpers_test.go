package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func positionalArgs() []string {
	var args []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			continue
		}
		args = append(args, arg)
	}
	return args
}

func resolveInput(t *testing.T, value string) string {
	t.Helper()
	if filepath.IsAbs(value) {
		return value
	}
	roots := []string{}
	if srcDir := os.Getenv("TEST_SRCDIR"); srcDir != "" {
		if workspace := os.Getenv("TEST_WORKSPACE"); workspace != "" {
			roots = append(roots, filepath.Join(srcDir, workspace))
		}
		roots = append(roots, srcDir)
	}
	roots = append(roots, ".")
	if cwd, err := os.Getwd(); err == nil {
		roots = append(roots, cwd)
	}
	for _, root := range roots {
		candidate := filepath.Join(root, value)
		if _, err := os.Stat(candidate); err == nil {
			return candidate
		}
	}
	t.Fatalf("cannot resolve test input %q", value)
	return ""
}

func hermeticGitEnv(t *testing.T, gitBinary string) []string {
	t.Helper()
	git := resolveInput(t, gitBinary)
	binDir := t.TempDir()
	for _, name := range []string{"git", "git-receive-pack", "git-upload-pack"} {
		if err := os.Symlink(git, filepath.Join(binDir, name)); err != nil {
			t.Fatalf("symlink %s: %v", name, err)
		}
	}
	env := append([]string{}, os.Environ()...)
	env = append(env, "PATH="+binDir+string(os.PathListSeparator)+os.Getenv("PATH"))
	return env
}

func bunTestCommand(launcher string, env []string, args ...string) *exec.Cmd {
	cmd := exec.Command(launcher, args...)
	cmd.Env = append(append([]string{}, env...), "NO_COLOR=1")
	return cmd
}
