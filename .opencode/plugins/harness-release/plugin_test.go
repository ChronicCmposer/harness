package main

import (
	"bytes"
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

func TestPluginTests(t *testing.T) {
	args := positionalArgs()
	if len(args) < 4 {
		t.Fatalf("expected git binary, bun binary, plugin index, and test files, got %v", args)
	}
	gitEnv := hermeticGitEnv(t, args[0])
	bun := resolveInput(t, args[1])
	for _, raw := range args[3:] {
		testFile := resolveInput(t, raw)
		t.Run(filepath.Base(testFile), func(t *testing.T) {
			cmd := exec.Command(bun, "test", testFile)
			cmd.Env = append(append([]string{}, gitEnv...), "NO_COLOR=1")
			out, err := cmd.CombinedOutput()
			if err != nil {
				t.Fatalf("bun test %s failed: %v\n%s", testFile, err, out)
			}
			t.Log(string(out))
		})
	}
}

func TestPluginBundle(t *testing.T) {
	args := positionalArgs()
	if len(args) < 3 {
		t.Fatalf("expected git binary, bun binary, and plugin index, got %v", args)
	}
	gitEnv := hermeticGitEnv(t, args[0])
	bun := resolveInput(t, args[1])
	index := resolveInput(t, args[2])
	outFile := filepath.Join(t.TempDir(), "harness-release.plugin.mjs")
	cmd := exec.Command(
		bun,
		"build",
		index,
		"--target=node",
		"--format=esm",
		"--outfile="+outFile,
		"--external=@opencode/plugin/*",
		"--external=effect",
		"--external=effect/*",
	)
	cmd.Env = gitEnv
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("bun build failed: %v\n%s", err, out)
	}
	bundled, err := os.ReadFile(outFile)
	if err != nil {
		t.Fatalf("read bundle: %v", err)
	}
	for _, needle := range [][]byte{
		[]byte("@opencode/plugin/effect"),
		[]byte("effect"),
		[]byte("harness_commit"),
		[]byte("harness_bump_patch"),
		[]byte("harness_release_build"),
		[]byte("harness_release_publish"),
	} {
		if !bytes.Contains(bundled, needle) {
			t.Fatalf("bundle missing %q", needle)
		}
	}
	if bytes.Contains(bundled, []byte("node_modules/@opencode/plugin")) {
		t.Fatalf("bundle inlined @opencode/plugin")
	}
}
