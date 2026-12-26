package main

import (
	"debug/elf"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

var expectedImageELFFiles = []string{
	"bin/bash",
	"bin/bazelisk",
	"bin/browse",
	"bin/bun",
	"bin/busybox",
	"bin/direnv",
	"bin/entrypoint",
	"bin/file",
	"bin/gh",
	"bin/git",
	"bin/git-remote-http",
	"bin/grep",
	"bin/jq",
	"bin/opencode",
	"bin/opencode-shell",
	"bin/scp",
	"bin/sftp",
	"bin/ssh",
	"bin/ssh-add",
	"bin/ssh-agent",
	"bin/ssh-keygen",
	"bin/ssh-keyscan",
	"bin/yq",
	"lib/aarch64-linux-gnu/ld-linux-aarch64.so.1",
	"lib/aarch64-linux-gnu/libc.so.6",
	"lib/aarch64-linux-gnu/libdl.so.2",
	"lib/aarch64-linux-gnu/libgcc_s.so.1",
	"lib/aarch64-linux-gnu/libm.so.6",
	"lib/aarch64-linux-gnu/libnss_compat.so.2",
	"lib/aarch64-linux-gnu/libnss_dns.so.2",
	"lib/aarch64-linux-gnu/libnss_files.so.2",
	"lib/aarch64-linux-gnu/libpthread.so.0",
	"lib/aarch64-linux-gnu/libresolv.so.2",
	"lib/aarch64-linux-gnu/librt.so.1",
	"lib/aarch64-linux-gnu/libutil.so.1",
	"lib/aarch64-linux-gnu/libz.so.1",
	"usr/bin/python3.15",
	"usr/lib/aarch64-linux-gnu/libstdc++.so.6",
}

var strippedTargetELFFiles = []string{
	"bin/bash",
	"bin/bun",
	"bin/busybox",
	"bin/entrypoint",
	"bin/file",
	"bin/gh",
	"bin/git",
	"bin/git-remote-http",
	"bin/grep",
	"bin/jq",
	"bin/opencode",
	"bin/opencode-shell",
	"bin/scp",
	"bin/sftp",
	"bin/ssh",
	"bin/ssh-add",
	"bin/ssh-agent",
	"bin/ssh-keygen",
	"bin/ssh-keyscan",
	"lib/aarch64-linux-gnu/libz.so.1",
}

func isELFFile(path string) (bool, error) {
	f, err := os.Open(path)
	if err != nil {
		return false, err
	}
	defer f.Close()
	var magic [4]byte
	n, err := f.Read(magic[:])
	if err != nil && err != io.EOF {
		return false, err
	}
	if n < len(magic) {
		return false, nil
	}
	return magic[0] == 0x7f && magic[1] == 'E' && magic[2] == 'L' && magic[3] == 'F', nil
}

func TestOpencodeImageELFsAreStripped(t *testing.T) {
	var args []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		args = append(args, arg)
	}
	if len(args) != 3 {
		t.Fatalf("expected three composed image layer tars, got %d: %v", len(args), args)
	}

	root := t.TempDir()
	for _, arg := range args {
		extractLayer(t, resolveTestPath(t, arg), root)
	}

	found := map[string]bool{}
	err := filepath.WalkDir(root, func(path string, entry os.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if !entry.Type().IsRegular() {
			return nil
		}
		isELF, err := isELFFile(path)
		if err != nil {
			return err
		}
		if !isELF {
			return nil
		}
		rel, err := filepath.Rel(root, path)
		if err != nil {
			return err
		}
		found[filepath.ToSlash(rel)] = true
		return nil
	})
	if err != nil {
		t.Fatalf("walk composed image: %v", err)
	}

	for _, path := range expectedImageELFFiles {
		if !found[path] {
			t.Errorf("expected ELF /%s is missing from the composed image", path)
		}
	}
	for _, path := range strippedTargetELFFiles {
		if !found[path] {
			t.Errorf("stripped target ELF /%s is missing from the composed image", path)
		}
	}
	for path := range found {
		ef, err := elf.Open(filepath.Join(root, filepath.FromSlash(path)))
		if err != nil {
			t.Errorf("open /%s as ELF: %v", path, err)
			continue
		}
		for _, section := range ef.Sections {
			name := section.Name
			if name == ".symtab" || strings.HasPrefix(name, ".debug_") || strings.HasPrefix(name, ".zdebug_") {
				t.Errorf("ELF /%s retains section %s; every image ELF must be stripped", path, name)
			}
		}
		ef.Close()
	}
}
