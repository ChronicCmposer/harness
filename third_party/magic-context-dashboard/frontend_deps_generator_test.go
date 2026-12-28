package main

import (
	"encoding/base64"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func testIntegrity() string {
	return "sha512-" + base64.StdEncoding.EncodeToString(make([]byte, 64))
}

func writeLockFixture(t *testing.T, lock string) string {
	t.Helper()
	source := t.TempDir()
	dashboard := filepath.Join(source, "packages", "dashboard")
	if err := os.MkdirAll(dashboard, 0o770); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dashboard, "package.json"), []byte(`{"name":"@cortexkit/magic-context-dashboard","version":"0.1.0"}`), 0o660); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(source, "bun.lock"), []byte(lock), 0o660); err != nil {
		t.Fatal(err)
	}
	return source
}

func fixtureLock(packages string) string {
	integrity := testIntegrity()
	return `{
  // comments and trailing commas are expected in bun.lock
  "lockfileVersion": 1,
  "configVersion": 1,
  "workspaces": {
    "packages/dashboard": {
      "name": "@cortexkit/magic-context-dashboard",
      "version": "0.1.0",
      "dependencies": {
        "dep-a": "^1.0.0",
      },
      "devDependencies": {
        "dep-b": "^2.0.0",
      },
    },
    "packages/pi-plugin": {
      "name": "@cortexkit/pi-magic-context",
      "version": "0.49.154",
    },
  },
  "packages": {
    "dep-a": ["dep-a@1.0.0", "", {"dependencies": {"nested": "^1.0.0"}, "optionalDependencies": {"darwin-only": "1.0.0", "linux-only": "1.0.0"}}, "` + integrity + `"],
    "dep-b": ["dep-b@2.0.0", "", {"bin": {"dep-b": "cli.js"}}, "` + integrity + `"],
    "nested": ["nested@1.5.0", "", {}, "` + integrity + `"],
    "darwin-only": ["darwin-only@1.0.0", "", {"os": "darwin", "cpu": "x64"}, "` + integrity + `"],
    "linux-only": ["linux-only@1.0.0", "", {"os": "linux", "cpu": "arm64", "libc": "glibc"}, "` + integrity + `"],
    "pi-ai-086": ["@earendil-works/pi-ai@0.86.0", "", {}, "` + integrity + `"],
` + packages + `
  },
}`
}

func TestGenerateFromPathSelectsTargetClosureAndPinsRegistryURLs(t *testing.T) {
	lock := fixtureLock("")
	source := writeLockFixture(t, lock)
	generated, err := GenerateFromPath(source)
	if err != nil {
		t.Fatalf("GenerateFromPath: %v", err)
	}
	keys := []string{}
	for _, pkg := range generated.Packages {
		keys = append(keys, pkg.Key)
	}
	expected := []string{"dep-a", "dep-b", "linux-only", "nested", "pi-ai-086"}
	if strings.Join(keys, ",") != strings.Join(expected, ",") {
		t.Fatalf("unexpected closure: %v", keys)
	}
	if generated.Source.Name != "@cortexkit/magic-context-dashboard" || generated.Source.Version != "0.1.0" {
		t.Fatalf("unexpected source: %+v", generated.Source)
	}
	if generated.Source.Target != (Target{OS: "linux", CPU: "arm64", Libc: "glibc"}) {
		t.Fatalf("unexpected target: %+v", generated.Source.Target)
	}
	if generated.Source.LockSHA256 != Sha256Hex([]byte(lock)) {
		t.Fatalf("lock sha256 mismatch")
	}
	byKey := map[string]Package{}
	for _, pkg := range generated.Packages {
		byKey[pkg.Key] = pkg
		if !strings.HasPrefix(pkg.URL, "https://registry.npmjs.org/") {
			t.Fatalf("package %q has unpinned URL %q", pkg.Key, pkg.URL)
		}
		if err := ValidateIntegrity(pkg.Integrity); err != nil {
			t.Fatalf("package %q integrity: %v", pkg.Key, err)
		}
	}
	if byKey["pi-ai-086"].Dest != "packages/pi-plugin/node_modules/pi-ai-086" {
		t.Fatalf("unexpected pi-ai destination %q", byKey["pi-ai-086"].Dest)
	}
	if byKey["dep-a"].Dest != "node_modules/dep-a" || byKey["nested"].Dest != "node_modules/nested" {
		t.Fatalf("unexpected destinations: %+v %+v", byKey["dep-a"], byKey["nested"])
	}
	if byKey["linux-only"].Platform == nil || byKey["linux-only"].Platform.CPU[0] != "arm64" {
		t.Fatalf("linux-only platform filter missing: %+v", byKey["linux-only"].Platform)
	}
	if generated.InstallScripts.Policy != InstallScriptPolicy || len(generated.InstallScripts.Packages) != 0 {
		t.Fatalf("unexpected install scripts: %+v", generated.InstallScripts)
	}
}

func TestGenerateFromPathFailsOnMissingDependency(t *testing.T) {
	lock := strings.Replace(fixtureLock(""), `"dep-a": "^1.0.0"`, `"dep-missing": "^1.0.0"`, 1)
	source := writeLockFixture(t, lock)
	if _, err := GenerateFromPath(source); err == nil || !strings.Contains(err.Error(), "missing from bun.lock") {
		t.Fatalf("expected missing dependency error, got %v", err)
	}
}

func TestGenerateFromPathRejectsNonRegistryPackage(t *testing.T) {
	lock := fixtureLock("")
	lock = strings.Replace(lock, `"nested": ["nested@1.5.0", "", {}, "`+testIntegrity()+`"]`, `"nested": ["nested@1.5.0", "git+https://example.com/nested.tgz", {}, "`+testIntegrity()+`"]`, 1)
	source := writeLockFixture(t, lock)
	if _, err := GenerateFromPath(source); err == nil || !strings.Contains(err.Error(), "unsupported registry field") {
		t.Fatalf("expected unsupported registry error, got %v", err)
	}
}

func TestMarshalManifestEmitsTrailingNewline(t *testing.T) {
	generated, err := GenerateFromPath(writeLockFixture(t, fixtureLock("")))
	if err != nil {
		t.Fatal(err)
	}
	data, err := MarshalManifest(generated)
	if err != nil {
		t.Fatal(err)
	}
	if !strings.HasSuffix(string(data), "\n") {
		t.Fatal("manifest must end with a newline")
	}
	if err := ValidateJSON(data); err != nil {
		t.Fatalf("ValidateJSON: %v", err)
	}
}
