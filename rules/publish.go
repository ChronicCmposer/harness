package main

import (
	"fmt"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"

	"github.com/bazelbuild/rules_go/go/runfiles"
)

const deploymentPrefix = "deployments"

func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, "publish:", err)
		os.Exit(1)
	}
}

func run() error {
	rf, err := runfiles.New()
	if err != nil {
		return fmt.Errorf("initialize runfiles: %w", err)
	}

	home, err := os.UserHomeDir()
	if err != nil {
		return fmt.Errorf("find home directory: %w", err)
	}

	downloads := filepath.Join(home, "Downloads")
	if err := os.MkdirAll(downloads, 0o755); err != nil {
		return fmt.Errorf("create Downloads directory: %w", err)
	}

	count := 0
	err = fs.WalkDir(rf, deploymentPrefix, func(name string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if entry.IsDir() {
			return nil
		}

		destination := filepath.Join(downloads, path.Base(name))
		if err := copyFromRunfiles(rf, name, destination); err != nil {
			return err
		}

		fmt.Println(destination)
		count++
		return nil
	})
	if err != nil {
		return fmt.Errorf("scan runfiles prefix %q: %w", deploymentPrefix, err)
	}
	if count == 0 {
		return fmt.Errorf("no files found under runfiles prefix %q", deploymentPrefix)
	}

	return nil
}

func copyFromRunfiles(rf fs.FS, source, destination string) error {
	in, err := rf.Open(source)
	if err != nil {
		return fmt.Errorf("open runfile %q: %w", source, err)
	}
	defer in.Close()

	out, err := os.Create(destination)
	if err != nil {
		return fmt.Errorf("create destination %q: %w", destination, err)
	}

	if _, err := io.Copy(out, in); err != nil {
		out.Close()
		return fmt.Errorf("copy %q to %q: %w", source, destination, err)
	}

	if err := out.Close(); err != nil {
		return fmt.Errorf("close destination %q: %w", destination, err)
	}

	return nil
}
