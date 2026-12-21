package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func fixtureIntegrity() string {
	return "sha512-" + base64.StdEncoding.EncodeToString(bytes.Repeat([]byte{0x5a}, 64))
}

func writeFixture(t *testing.T, files map[string]string) string {
	t.Helper()
	root := t.TempDir()
	for name, content := range files {
		full := filepath.Join(root, filepath.FromSlash(name))
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatalf("mkdir %s: %v", name, err)
		}
		if err := os.WriteFile(full, []byte(content), 0o644); err != nil {
			t.Fatalf("write %s: %v", name, err)
		}
	}
	return root
}

func fixtureFiles() map[string]string {
	integrity := fixtureIntegrity()
	lock := fmt.Sprintf(`{
  "lockfileVersion": 1,
  "configVersion": 1,
  "workspaces": {
    "": {
      "name": "opencode",
      "dependencies": {
        "@opencode/app": "workspace:*",
      },
    },
    "packages/app": {
      "name": "@opencode/app",
      "version": "2.6.6",
      "dependencies": {
        "@opencode/lib": "workspace:*",
        "foo": "1.0.0",
      },
    },
    "packages/lib": {
      "name": "@opencode/lib",
      "version": "2.6.6",
    },
  },
  "trustedDependencies": ["esbuild"],
  "patchedDependencies": {
    "foo@1.0.0": "patches/foo@1.0.0.patch",
  },
  "packages": {
    "@opencode/app": ["@opencode/app@workspace:packages/app"],
    "@opencode/lib": ["@opencode/lib@workspace:packages/lib"],
    "foo": ["foo@1.0.0", "", { "hasInstallScript": true }, %q],
    "foo/semver": ["semver@6.3.1", "", {}, %q],
    "bar": ["bar@2.0.0", "", { "os": "linux", "cpu": "arm64", "libc": "glibc" }, %q],
    "bar-darwin": ["bar-darwin@2.0.0", "", { "os": "darwin", "cpu": "arm64" }, %q],
    "bar-darwin/child": ["child@2.0.0", "", {}, %q],
    "bar-musl": ["bar-musl@2.0.0", "", { "os": "linux", "cpu": "arm64" }, %q],
    "alias": ["real-package@3.0.0", "", {}, %q],
  },
}`, integrity, integrity, integrity, integrity, integrity, integrity, integrity)
	return map[string]string{
		"package.json": `{
  "name": "opencode",
  "version": "2.6.6",
  "trustedDependencies": ["esbuild", "node-pty"],
  "patchedDependencies": {
    "foo@1.0.0": "patches/foo@1.0.0.patch"
  }
}`,
		"bun.lock":                         lock,
		"packages/app/package.json":        `{"name":"@opencode/app","version":"2.6.6"}`,
		"packages/lib/package.json":        `{"name":"@opencode/lib","version":"2.6.6"}`,
		"patches/foo@1.0.0.patch":          "diff --git a/x b/x\n",
	}
}

func TestGenerateManifestDeterministicAndComplete(t *testing.T) {
	source := writeFixture(t, fixtureFiles())
	first, err := GenerateFromPath(source)
	if err != nil {
		t.Fatalf("GenerateFromPath: %v", err)
	}
	second, err := GenerateFromPath(source)
	if err != nil {
		t.Fatalf("GenerateFromPath second: %v", err)
	}
	firstBytes, err := MarshalManifest(first)
	if err != nil {
		t.Fatalf("MarshalManifest: %v", err)
	}
	secondBytes, err := MarshalManifest(second)
	if err != nil {
		t.Fatalf("MarshalManifest second: %v", err)
	}
	if !bytes.Equal(firstBytes, secondBytes) {
		t.Fatalf("manifest output is not deterministic")
	}
	if err := ValidateJSON(firstBytes); err != nil {
		t.Fatalf("ValidateJSON: %v", err)
	}
	if first.Source.Name != "opencode" || first.Source.Version != "2.6.6" {
		t.Fatalf("unexpected source: %+v", first.Source)
	}
	if first.Source.Target != (Target{OS: "linux", CPU: "arm64", Libc: "glibc"}) {
		t.Fatalf("unexpected target: %+v", first.Source.Target)
	}
	if len(first.Packages) != 4 {
		t.Fatalf("expected 4 target-compatible packages, got %d: %+v", len(first.Packages), first.Packages)
	}
	byKey := map[string]Package{}
	for _, pkg := range first.Packages {
		byKey[pkg.Key] = pkg
	}
	if _, ok := byKey["bar-darwin"]; ok {
		t.Fatalf("darwin package was not filtered")
	}
	if _, ok := byKey["bar-darwin/child"]; ok {
		t.Fatalf("package nested under an incompatible ancestor was not filtered")
	}
	if _, ok := byKey["bar-musl"]; ok {
		t.Fatalf("musl package was not filtered")
	}
	foo := byKey["foo"]
	if foo.Dest != "node_modules/foo" {
		t.Fatalf("unexpected foo dest: %q", foo.Dest)
	}
	if foo.URL != "https://registry.npmjs.org/foo/-/foo-1.0.0.tgz" {
		t.Fatalf("unexpected foo url: %q", foo.URL)
	}
	if foo.Patch != "patches/foo@1.0.0.patch" {
		t.Fatalf("unexpected foo patch: %q", foo.Patch)
	}
	if !foo.HasInstallScript {
		t.Fatalf("foo install script flag missing")
	}
	alias := byKey["alias"]
	if alias.Name != "real-package" || alias.Dest != "node_modules/alias" {
		t.Fatalf("alias resolution mismatch: %+v", alias)
	}
	if alias.URL != "https://registry.npmjs.org/real-package/-/real-package-3.0.0.tgz" {
		t.Fatalf("unexpected alias url: %q", alias.URL)
	}
	semver := byKey["foo/semver"]
	if semver.Dest != "node_modules/foo/node_modules/semver" {
		t.Fatalf("unexpected nested dest: %q", semver.Dest)
	}
	if len(first.Workspaces) != 2 || first.Workspaces[0].Link != "node_modules/@opencode/app" || first.Workspaces[0].Path != "packages/app" {
		t.Fatalf("unexpected workspaces: %+v", first.Workspaces)
	}
	if len(first.Patches) != 1 || first.Patches[0].SHA256 != sha256Hex([]byte("diff --git a/x b/x\n")) {
		t.Fatalf("unexpected patches: %+v", first.Patches)
	}
	if first.InstallScripts.Policy != "never_run" {
		t.Fatalf("unexpected install script policy: %q", first.InstallScripts.Policy)
	}
	if len(first.InstallScripts.TrustedDependencies) != 1 || first.InstallScripts.TrustedDependencies[0] != "esbuild" {
		t.Fatalf("unexpected trusted dependencies: %+v", first.InstallScripts.TrustedDependencies)
	}
	if len(first.InstallScripts.DeclaredTrustedDependencies) != 2 || first.InstallScripts.DeclaredTrustedDependencies[0] != "esbuild" || first.InstallScripts.DeclaredTrustedDependencies[1] != "node-pty" {
		t.Fatalf("unexpected declared trusted dependencies: %+v", first.InstallScripts.DeclaredTrustedDependencies)
	}
	if len(first.InstallScripts.Packages) != 1 || first.InstallScripts.Packages[0].Key != "foo" || first.InstallScripts.Packages[0].Disposition != "not_run" {
		t.Fatalf("unexpected install script packages: %+v", first.InstallScripts.Packages)
	}
	raw, err := json.Marshal(first.Source)
	if err != nil {
		t.Fatalf("marshal source: %v", err)
	}
	if !strings.Contains(string(raw), `"lock_sha256"`) {
		t.Fatalf("lock sha missing: %s", raw)
	}
}

func TestGenerateFromTarGz(t *testing.T) {
	directory := writeFixture(t, fixtureFiles())
	fromDir, err := GenerateFromPath(directory)
	if err != nil {
		t.Fatalf("GenerateFromPath dir: %v", err)
	}
	archivePath := filepath.Join(t.TempDir(), "opencode-v2.6.6.tar.gz")
	file, err := os.Create(archivePath)
	if err != nil {
		t.Fatalf("create archive: %v", err)
	}
	gzipWriter := gzip.NewWriter(file)
	tarWriter := tar.NewWriter(gzipWriter)
	for name, content := range fixtureFiles() {
		payload := []byte(content)
		header := &tar.Header{
			Name: "opencode-2.6.6/" + name,
			Mode: 0o644,
			Size: int64(len(payload)),
		}
		if err := tarWriter.WriteHeader(header); err != nil {
			t.Fatalf("write header %s: %v", name, err)
		}
		if _, err := tarWriter.Write(payload); err != nil {
			t.Fatalf("write %s: %v", name, err)
		}
	}
	if err := tarWriter.Close(); err != nil {
		t.Fatalf("close tar: %v", err)
	}
	if err := gzipWriter.Close(); err != nil {
		t.Fatalf("close gzip: %v", err)
	}
	if err := file.Close(); err != nil {
		t.Fatalf("close archive: %v", err)
	}
	fromArchive, err := GenerateFromPath(archivePath)
	if err != nil {
		t.Fatalf("GenerateFromPath archive: %v", err)
	}
	dirBytes, err := MarshalManifest(fromDir)
	if err != nil {
		t.Fatalf("MarshalManifest dir: %v", err)
	}
	archiveBytes, err := MarshalManifest(fromArchive)
	if err != nil {
		t.Fatalf("MarshalManifest archive: %v", err)
	}
	if !bytes.Equal(dirBytes, archiveBytes) {
		t.Fatalf("archive and directory generation differ")
	}
}

func TestGenerateRejectsMissingIntegrity(t *testing.T) {
	files := fixtureFiles()
	integrity := fixtureIntegrity()
	files["bun.lock"] = strings.Replace(files["bun.lock"], `"foo": ["foo@1.0.0", "", { "hasInstallScript": true }, "`+integrity+`"]`, `"foo": ["foo@1.0.0", "", { "hasInstallScript": true }, ""]`, 1)
	source := writeFixture(t, files)
	if _, err := GenerateFromPath(source); err == nil || !strings.Contains(err.Error(), "integrity") {
		t.Fatalf("expected integrity error, got %v", err)
	}
}

func TestGenerateRejectsMissingPatchFile(t *testing.T) {
	files := fixtureFiles()
	delete(files, "patches/foo@1.0.0.patch")
	source := writeFixture(t, files)
	if _, err := GenerateFromPath(source); err == nil || !strings.Contains(err.Error(), "patches/foo@1.0.0.patch") {
		t.Fatalf("expected missing patch error, got %v", err)
	}
}

func TestGenerateRejectsWorkspaceManifestMismatch(t *testing.T) {
	files := fixtureFiles()
	files["packages/app/package.json"] = `{"name":"@opencode/other","version":"2.6.6"}`
	source := writeFixture(t, files)
	if _, err := GenerateFromPath(source); err == nil || !strings.Contains(err.Error(), "does not match") {
		t.Fatalf("expected workspace mismatch error, got %v", err)
	}
}

func TestGenerateRejectsUnsafeWorkspacePath(t *testing.T) {
	files := fixtureFiles()
	files["bun.lock"] = strings.Replace(files["bun.lock"], `"packages/app"`, `"../app"`, 1)
	files["bun.lock"] = strings.Replace(files["bun.lock"], `@workspace:packages/app`, `@workspace:../app`, 1)
	source := writeFixture(t, files)
	if _, err := GenerateFromPath(source); err == nil || !strings.Contains(err.Error(), "..") {
		t.Fatalf("expected unsafe workspace path error, got %v", err)
	}
}

func validManifestForValidation(t *testing.T) Manifest {
	t.Helper()
	source := writeFixture(t, fixtureFiles())
	manifest, err := GenerateFromPath(source)
	if err != nil {
		t.Fatalf("GenerateFromPath: %v", err)
	}
	return manifest
}

func TestValidateRejectsDuplicateDestinations(t *testing.T) {
	manifest := validManifestForValidation(t)
	manifest.Packages[1].Dest = manifest.Packages[0].Dest
	err := ValidateManifest(manifest)
	if err == nil || !strings.Contains(err.Error(), "duplicate destination") {
		t.Fatalf("expected duplicate destination error, got %v", err)
	}
}

func TestValidateRejectsMissingURLAndHash(t *testing.T) {
	manifest := validManifestForValidation(t)
	manifest.Packages[0].URL = ""
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "missing url") {
		t.Fatalf("expected missing url error, got %v", err)
	}
	manifest = validManifestForValidation(t)
	manifest.Packages[0].Integrity = ""
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "missing integrity") {
		t.Fatalf("expected missing integrity error, got %v", err)
	}
}

func TestValidateRejectsUnsafeDestination(t *testing.T) {
	manifest := validManifestForValidation(t)
	manifest.Packages[0].Dest = "../node_modules/escape"
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "..") {
		t.Fatalf("expected unsafe destination error, got %v", err)
	}
}

func TestValidateRejectsMissingPatchReference(t *testing.T) {
	manifest := validManifestForValidation(t)
	for index := range manifest.Packages {
		if manifest.Packages[index].Patch != "" {
			manifest.Packages[index].Patch = "patches/missing.patch"
		}
	}
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "patch") {
		t.Fatalf("expected patch reference error, got %v", err)
	}
}

func TestValidateRejectsInstallScriptExecution(t *testing.T) {
	manifest := validManifestForValidation(t)
	manifest.InstallScripts.Policy = "run"
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "install_scripts.policy") {
		t.Fatalf("expected install script policy error, got %v", err)
	}
	manifest = validManifestForValidation(t)
	manifest.InstallScripts.Packages[0].Disposition = "run"
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "disposition") {
		t.Fatalf("expected install script disposition error, got %v", err)
	}
}

func TestValidateRejectsIncompatiblePlatformFilter(t *testing.T) {
	manifest := validManifestForValidation(t)
	manifest.Packages[0].Platform = &PlatformFilter{OS: []string{"darwin"}}
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "incompatible with target") {
		t.Fatalf("expected platform compatibility error, got %v", err)
	}
}

func TestValidateRejectsWorkspaceLinkMismatch(t *testing.T) {
	manifest := validManifestForValidation(t)
	manifest.Workspaces[0].Link = "node_modules/wrong"
	if err := ValidateManifest(manifest); err == nil || !strings.Contains(err.Error(), "link") {
		t.Fatalf("expected workspace link error, got %v", err)
	}
}
