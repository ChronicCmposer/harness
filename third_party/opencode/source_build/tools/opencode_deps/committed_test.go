package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func readCommittedManifest(t *testing.T) []byte {
	t.Helper()
	rel := filepath.Join("third_party", "opencode", "source_build", "npm.lock.json")
	candidates := []string{}
	if runfiles := os.Getenv("TEST_SRCDIR"); runfiles != "" {
		if workspace := os.Getenv("TEST_WORKSPACE"); workspace != "" {
			candidates = append(candidates, filepath.Join(runfiles, workspace, rel))
		}
		candidates = append(candidates, filepath.Join(runfiles, "_main", rel))
	}
	candidates = append(candidates, rel, filepath.Join("..", "..", rel))
	for _, candidate := range candidates {
		data, err := os.ReadFile(candidate)
		if err == nil {
			return data
		}
	}
	t.Fatalf("unable to locate committed manifest %s (tried %v)", rel, candidates)
	return nil
}

func TestCommittedManifestValid(t *testing.T) {
	data := readCommittedManifest(t)
	if err := ValidateJSON(data); err != nil {
		t.Fatalf("ValidateJSON: %v", err)
	}
	var manifest Manifest
	if err := json.Unmarshal(data, &manifest); err != nil {
		t.Fatalf("decode committed manifest: %v", err)
	}
	if manifest.Source.Name != "opencode" || manifest.Source.Version != "2.6.6" {
		t.Fatalf("unexpected source: %+v", manifest.Source)
	}
	if manifest.Source.Target != (Target{OS: "linux", CPU: "arm64", Libc: "glibc"}) {
		t.Fatalf("unexpected target: %+v", manifest.Source.Target)
	}
	if len(manifest.Packages) < 1000 {
		t.Fatalf("expected at least 1000 target-compatible packages, got %d", len(manifest.Packages))
	}
	if len(manifest.Workspaces) != 36 {
		t.Fatalf("expected 36 workspaces, got %d", len(manifest.Workspaces))
	}
	if len(manifest.Patches) != 11 {
		t.Fatalf("expected 11 locked dependency patches, got %d", len(manifest.Patches))
	}
	byKey := map[string]Package{}
	for _, pkg := range manifest.Packages {
		byKey[pkg.Key] = pkg
	}
	required := []string{
		"@opencode/pty",
		"@opencode/pty-linux-arm64-gnu",
		"@parcel/watcher-linux-arm64-glibc",
		"@opentui/core-linux-arm64",
		"@ff-labs/fff-bin-linux-arm64-gnu",
		"@number0/iroh-linux-arm64-gnu",
		"@yuuang/ffi-rs-linux-arm64-gnu",
		"@lydell/node-pty-linux-arm64",
		"@typescript/native",
	}
	for _, key := range required {
		if _, ok := byKey[key]; !ok {
			t.Fatalf("required package %q is missing from committed manifest", key)
		}
	}
	excluded := []string{
		"@opencode/pty-linux-arm64-musl",
		"@opentui/core-darwin-arm64",
		"@esbuild/win32-arm64",
		"@parcel/watcher-linux-x64-glibc",
		"@opentui/core-linux-arm64-musl",
	}
	for _, key := range excluded {
		if _, ok := byKey[key]; ok {
			t.Fatalf("incompatible package %q is present in committed manifest", key)
		}
	}
	ptyBinding := byKey["@opencode/pty-linux-arm64-gnu"]
	if ptyBinding.Dest != "node_modules/@opencode/pty-linux-arm64-gnu" {
		t.Fatalf("unexpected pty binding dest: %q", ptyBinding.Dest)
	}
	if ptyBinding.URL != "https://registry.npmjs.org/@opencode/pty-linux-arm64-gnu/-/pty-linux-arm64-gnu-0.6.1.tgz" {
		t.Fatalf("unexpected pty binding url: %q", ptyBinding.URL)
	}
	alias := byKey["@typescript/native"]
	if alias.Name != "typescript" || alias.Version != "7.1.0-beta" || alias.Dest != "node_modules/@typescript/native" {
		t.Fatalf("unexpected alias entry: %+v", alias)
	}
	if manifest.InstallScripts.Policy != "never_run" {
		t.Fatalf("unexpected install script policy: %q", manifest.InstallScripts.Policy)
	}
	if len(manifest.InstallScripts.TrustedDependencies) != 1 || manifest.InstallScripts.TrustedDependencies[0] != "esbuild" {
		t.Fatalf("unexpected trusted dependencies: %+v", manifest.InstallScripts.TrustedDependencies)
	}
	if len(manifest.InstallScripts.Packages) != 5 {
		t.Fatalf("expected 5 install-script packages, got %d", len(manifest.InstallScripts.Packages))
	}
}
