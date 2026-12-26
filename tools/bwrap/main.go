package main

import (
	"bufio"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
)

const (
	runfileBinary  = "usr/bin/bwrap"
	runfileLibDir  = "lib/aarch64-linux-gnu"
	runfilePcreDir = "usr/lib/aarch64-linux-gnu"
	libraryPathKey = "LD_LIBRARY_PATH="
)

func isExecutable(path string) bool {
	info, err := os.Stat(path)
	if err != nil {
		return false
	}
	return info.Mode().IsRegular() && info.Mode().Perm()&0111 != 0
}

func isRepoRoot(root string) bool {
	if !isExecutable(filepath.Join(root, filepath.FromSlash(runfileBinary))) {
		return false
	}
	info, err := os.Stat(filepath.Join(root, filepath.FromSlash(runfileLibDir)))
	return err == nil && info.IsDir()
}

func repoRootInDir(dir string) (string, bool) {
	if isRepoRoot(dir) {
		return dir, true
	}
	entries, err := os.ReadDir(dir)
	if err != nil {
		return "", false
	}
	for _, entry := range entries {
		if !entry.IsDir() && entry.Type()&os.ModeSymlink == 0 {
			continue
		}
		candidate := filepath.Join(dir, entry.Name())
		if isRepoRoot(candidate) {
			return candidate, true
		}
	}
	return "", false
}

func resolveFromManifest(manifest string) (string, bool) {
	file, err := os.Open(manifest)
	if err != nil {
		return "", false
	}
	defer file.Close()
	suffix := "/" + runfileBinary
	scanner := bufio.NewScanner(file)
	for scanner.Scan() {
		line := scanner.Text()
		fields := strings.Fields(line)
		if len(fields) < 2 {
			continue
		}
		key := fields[0]
		if key != runfileBinary && !strings.HasSuffix(key, suffix) {
			continue
		}
		value := strings.TrimSpace(strings.TrimPrefix(line, key))
		if !strings.HasSuffix(value, suffix) {
			continue
		}
		root := strings.TrimSuffix(value, suffix)
		if isRepoRoot(root) {
			return root, true
		}
	}
	return "", false
}

func resolveRepoRoot(getenv func(string) string, executable func() (string, error)) (string, error) {
	if dir := getenv("RUNFILES_DIR"); dir != "" {
		if root, ok := repoRootInDir(dir); ok {
			return root, nil
		}
	}
	if manifest := getenv("RUNFILES_MANIFEST_FILE"); manifest != "" {
		if root, ok := resolveFromManifest(manifest); ok {
			return root, nil
		}
	}
	if path, err := executable(); err == nil {
		if root, ok := repoRootInDir(path + ".runfiles"); ok {
			return root, nil
		}
		if root, ok := resolveFromManifest(path + ".runfiles_manifest"); ok {
			return root, nil
		}
		dir := filepath.Dir(path)
		for {
			if root, ok := repoRootInDir(dir); ok {
				return root, nil
			}
			parent := filepath.Dir(dir)
			if parent == dir {
				break
			}
			dir = parent
		}
	}
	return "", errors.New("cannot locate pinned bubblewrap runfiles")
}

func libraryDirs(root string) []string {
	dirs := make([]string, 0, 2)
	for _, relative := range []string{runfileLibDir, runfilePcreDir} {
		dir := filepath.Join(root, filepath.FromSlash(relative))
		if info, err := os.Stat(dir); err == nil && info.IsDir() {
			dirs = append(dirs, dir)
		}
	}
	return dirs
}

func buildEnv(environ []string, libDirs []string) []string {
	existing := ""
	without := make([]string, 0, len(environ)+1)
	for _, entry := range environ {
		if strings.HasPrefix(entry, libraryPathKey) {
			value := strings.TrimPrefix(entry, libraryPathKey)
			if existing == "" {
				existing = value
			} else if value != "" {
				existing += ":" + value
			}
			continue
		}
		without = append(without, entry)
	}
	parts := append([]string{}, libDirs...)
	if existing != "" {
		parts = append(parts, existing)
	}
	if len(parts) > 0 {
		without = append(without, libraryPathKey+strings.Join(parts, ":"))
	}
	return without
}

func run(args []string, getenv func(string) string, executable func() (string, error), environ []string, stdin io.Reader, stdout, stderr io.Writer) int {
	root, err := resolveRepoRoot(getenv, executable)
	if err != nil {
		fmt.Fprintln(stderr, "bwrap:", err)
		return 1
	}
	dirs := libraryDirs(root)
	if len(dirs) == 0 {
		fmt.Fprintln(stderr, "bwrap: pinned bubblewrap library directory is missing")
		return 1
	}
	binary := filepath.Join(root, filepath.FromSlash(runfileBinary))
	command := exec.Command(binary, args...)
	command.Env = buildEnv(environ, dirs)
	command.Stdin = stdin
	command.Stdout = stdout
	command.Stderr = stderr
	if err := command.Run(); err != nil {
		var exitError *exec.ExitError
		if errors.As(err, &exitError) {
			return exitError.ExitCode()
		}
		fmt.Fprintln(stderr, "bwrap:", err)
		return 1
	}
	return 0
}

func main() {
	os.Exit(run(os.Args[1:], os.Getenv, os.Executable, os.Environ(), os.Stdin, os.Stdout, os.Stderr))
}
