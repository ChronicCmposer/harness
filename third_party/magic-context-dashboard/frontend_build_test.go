package main

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeFile(t *testing.T, path, content string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o770); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(content), 0o660); err != nil {
		t.Fatal(err)
	}
}

func TestWriteRustAssetModuleGeneratesLookupTable(t *testing.T) {
	root := t.TempDir()
	dist := filepath.Join(root, "frontend.dist")
	writeFile(t, filepath.Join(dist, "index.html"), "<html></html>")
	writeFile(t, filepath.Join(dist, "assets", "app.js"), "console.log(1);")
	writeFile(t, filepath.Join(dist, "assets", "app.css"), "body{}")
	assetsPath := filepath.Join(root, "frontend_assets.rs")
	if err := writeRustAssetModule(dist, assetsPath); err != nil {
		t.Fatalf("writeRustAssetModule: %v", err)
	}
	data, err := os.ReadFile(assetsPath)
	if err != nil {
		t.Fatal(err)
	}
	content := string(data)
	for _, fragment := range []string{
		"pub struct Asset",
		"pub data: &'static [u8]",
		"pub content_type: &'static str",
		"pub fn get(path: &str) -> Option<Asset>",
		`"index.html" => Some(Asset {`,
		`data: include_bytes!("frontend.dist/index.html"),`,
		`content_type: "text/html; charset=utf-8",`,
		`"assets/app.js" => Some(Asset {`,
		`content_type: "text/javascript; charset=utf-8",`,
		`content_type: "text/css; charset=utf-8",`,
		"_ => None,",
	} {
		if !strings.Contains(content, fragment) {
			t.Fatalf("generated module is missing %q:\n%s", fragment, content)
		}
	}
	if strings.Contains(content, "//") || strings.Contains(content, "/*") {
		t.Fatalf("generated module must not contain comments:\n%s", content)
	}
}

func TestValidateDistRejectsMissingIndexEmptyFilesAndSymlinks(t *testing.T) {
	t.Run("missing index", func(t *testing.T) {
		dist := t.TempDir()
		writeFile(t, filepath.Join(dist, "app.js"), "x")
		if err := validateDist(dist); err == nil || !strings.Contains(err.Error(), "missing index.html") {
			t.Fatalf("expected missing index error, got %v", err)
		}
	})
	t.Run("empty file", func(t *testing.T) {
		dist := t.TempDir()
		writeFile(t, filepath.Join(dist, "index.html"), "")
		if err := validateDist(dist); err == nil || !strings.Contains(err.Error(), "non-empty regular file") {
			t.Fatalf("expected empty file error, got %v", err)
		}
	})
	t.Run("symlink", func(t *testing.T) {
		dist := t.TempDir()
		writeFile(t, filepath.Join(dist, "index.html"), "ok")
		if err := os.Symlink("index.html", filepath.Join(dist, "link.html")); err != nil {
			t.Fatal(err)
		}
		if err := validateDist(dist); err == nil || !strings.Contains(err.Error(), "symlink") {
			t.Fatalf("expected symlink error, got %v", err)
		}
	})
}

func TestContentTypeForPathMatchesServerMapping(t *testing.T) {
	cases := map[string]string{
		"index.html":     "text/html; charset=utf-8",
		"assets/app.js":  "text/javascript; charset=utf-8",
		"assets/app.mjs": "text/javascript; charset=utf-8",
		"assets/app.css": "text/css; charset=utf-8",
		"data.json":      "application/json; charset=utf-8",
		"icon.svg":       "image/svg+xml",
		"image.png":      "image/png",
		"font.woff2":     "application/octet-stream",
	}
	for path, expected := range cases {
		if got := contentTypeForPath(path); got != expected {
			t.Fatalf("contentTypeForPath(%q) = %q, want %q", path, got, expected)
		}
	}
}

func TestReadSourceManifestRejectsMalformedAndTraversalEntries(t *testing.T) {
	dir := t.TempDir()
	manifestPath := filepath.Join(dir, "source_manifest")
	if err := os.WriteFile(manifestPath, []byte("packages/dashboard/index.html\t/tmp/a\n"), 0o660); err != nil {
		t.Fatal(err)
	}
	entries, err := readSourceManifest(manifestPath)
	if err != nil || len(entries) != 1 || entries[0].Relative != "packages/dashboard/index.html" {
		t.Fatalf("readSourceManifest valid: %v %v", entries, err)
	}
	if err := os.WriteFile(manifestPath, []byte("../escape\t/tmp/a\n"), 0o660); err != nil {
		t.Fatal(err)
	}
	if _, err := readSourceManifest(manifestPath); err == nil {
		t.Fatal("expected traversal rejection")
	}
	if err := os.WriteFile(manifestPath, []byte("not-a-line\n"), 0o660); err != nil {
		t.Fatal(err)
	}
	if _, err := readSourceManifest(manifestPath); err == nil {
		t.Fatal("expected malformed line rejection")
	}
}

func TestCopySourcesCopiesContentAndStripsUndefinedEnvironment(t *testing.T) {
	sourceDir := t.TempDir()
	sourcePath := filepath.Join(sourceDir, "input.js")
	if err := os.WriteFile(sourcePath, []byte("export const value = 1;\n"), 0o660); err != nil {
		t.Fatal(err)
	}
	outDir := t.TempDir()
	if err := copySources([]sourceEntry{{Relative: "packages/dashboard/input.js", Path: sourcePath}}, outDir); err != nil {
		t.Fatalf("copySources: %v", err)
	}
	data, err := os.ReadFile(filepath.Join(outDir, "packages", "dashboard", "input.js"))
	if err != nil {
		t.Fatal(err)
	}
	if string(data) != "export const value = 1;\n" {
		t.Fatalf("unexpected copied content %q", data)
	}
}

func TestSanitizedEnvBlocksPathAndNetwork(t *testing.T) {
	env := map[string]string{}
	for _, entry := range sanitizedEnv("/scratch/home", "/scratch/tmp", "/scratch/cache") {
		key, value, _ := strings.Cut(entry, "=")
		env[key] = value
	}
	if env["PATH"] != "/nonexistent" || env["HOME"] != "/scratch/home" || env["TMPDIR"] != "/scratch/tmp" {
		t.Fatalf("unexpected env: %v", env)
	}
	for _, key := range []string{"HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"} {
		if env[key] != "http://127.0.0.1:1" {
			t.Fatalf("%s is not blackholed: %q", key, env[key])
		}
	}
}

func TestBuildFrontendRequiresIsolatedTMPDIR(t *testing.T) {
	t.Setenv("TMPDIR", "")
	if err := buildFrontend(buildOptions{}, nil, nil); err == nil || !strings.Contains(err.Error(), "TMPDIR must be set") {
		t.Fatalf("expected TMPDIR error, got %v", err)
	}
}

func TestVerifySourceWorkspaceChecksSourceHashes(t *testing.T) {
	rootDir := t.TempDir()
	packageJSON := `{"name":"@cortexkit/magic-context-dashboard","version":"0.1.0"}`
	lock := `{"lockfileVersion":1,"configVersion":1,"workspaces":{}}`
	writeFile(t, filepath.Join(rootDir, "packages", "dashboard", "package.json"), packageJSON)
	writeFile(t, filepath.Join(rootDir, "bun.lock"), lock)
	for _, rel := range []string{
		"packages/dashboard/vite.config.ts",
		"packages/dashboard/index.html",
		"packages/dashboard/scripts/generate-config-manifests.ts",
		"packages/dashboard/scripts/config-manifests.ts",
		"packages/dashboard/public/assets/theme-boot.js",
	} {
		writeFile(t, filepath.Join(rootDir, filepath.FromSlash(rel)), "x")
	}
	manifest := testManifest()
	manifest.Source.LockSHA256 = Sha256Hex([]byte(lock))
	manifest.Source.PackageJSONSHA256 = Sha256Hex([]byte(packageJSON))
	if err := verifySourceWorkspace(rootDir, manifest); err != nil {
		t.Fatalf("verifySourceWorkspace: %v", err)
	}
	manifest.Source.PackageJSONSHA256 = strings.Repeat("c", 64)
	if err := verifySourceWorkspace(rootDir, manifest); err == nil || !strings.Contains(err.Error(), "package.json sha256") {
		t.Fatalf("expected package.json hash error, got %v", err)
	}
	manifest.Source.PackageJSONSHA256 = Sha256Hex([]byte(packageJSON))
	manifest.Source.LockSHA256 = strings.Repeat("d", 64)
	if err := verifySourceWorkspace(rootDir, manifest); err == nil || !strings.Contains(err.Error(), "bun.lock sha256") {
		t.Fatalf("expected bun.lock hash error, got %v", err)
	}
}
