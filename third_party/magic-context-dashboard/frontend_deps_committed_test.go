package main

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func readCommittedManifest(t *testing.T) []byte {
	t.Helper()
	rel := filepath.Join("third_party", "magic-context-dashboard", "npm.lock.json")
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
	if manifest.Source.Name != "@cortexkit/magic-context-dashboard" || manifest.Source.Version != "0.1.0" {
		t.Fatalf("unexpected source: %+v", manifest.Source)
	}
	if manifest.Source.Target != (Target{OS: "linux", CPU: "arm64", Libc: "glibc"}) {
		t.Fatalf("unexpected target: %+v", manifest.Source.Target)
	}
	if len(manifest.Packages) != 194 {
		t.Fatalf("expected 194 locked packages, got %d", len(manifest.Packages))
	}
	if manifest.InstallScripts.Policy != InstallScriptPolicy || len(manifest.InstallScripts.Packages) != 0 {
		t.Fatalf("unexpected install scripts: %+v", manifest.InstallScripts)
	}
	byKey := map[string]Package{}
	for _, pkg := range manifest.Packages {
		byKey[pkg.Key] = pkg
		if !strings.HasPrefix(pkg.URL, "https://registry.npmjs.org/") {
			t.Fatalf("package %q URL %q is not the fixed registry", pkg.Key, pkg.URL)
		}
		if !strings.HasPrefix(pkg.Integrity, "sha512-") {
			t.Fatalf("package %q lacks sha512 integrity", pkg.Key)
		}
		if strings.HasSuffix(pkg.Dest, "-musl") || strings.Contains(pkg.Dest, "darwin") || strings.Contains(pkg.Dest, "win32") {
			t.Fatalf("package %q has non-target platform destination %q", pkg.Key, pkg.Dest)
		}
	}
	required := map[string]string{
		"vite":                            "node_modules/vite",
		"vite-plugin-solid":               "node_modules/vite-plugin-solid",
		"solid-js":                        "node_modules/solid-js",
		"typescript":                      "node_modules/typescript",
		"@biomejs/biome":                  "node_modules/@biomejs/biome",
		"@biomejs/cli-linux-arm64":        "node_modules/@biomejs/cli-linux-arm64",
		"@esbuild/linux-arm64":            "node_modules/@esbuild/linux-arm64",
		"@rollup/rollup-linux-arm64-gnu":  "node_modules/@rollup/rollup-linux-arm64-gnu",
		"@tauri-apps/cli":                 "node_modules/@tauri-apps/cli",
		"@tauri-apps/cli-linux-arm64-gnu": "node_modules/@tauri-apps/cli-linux-arm64-gnu",
		"pi-ai-086":                       "packages/pi-plugin/node_modules/pi-ai-086",
	}
	for key, dest := range required {
		pkg, ok := byKey[key]
		if !ok {
			t.Fatalf("required package %q is missing", key)
		}
		if pkg.Dest != dest {
			t.Fatalf("package %q destination %q does not match %q", key, pkg.Dest, dest)
		}
	}
}
