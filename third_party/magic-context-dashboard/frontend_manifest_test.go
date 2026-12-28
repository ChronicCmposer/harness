package main

import (
	"crypto/sha256"
	"encoding/base64"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func testManifest() Manifest {
	return Manifest{
		SchemaVersion: SchemaVersion,
		Source: SourceInfo{
			Name:              "@cortexkit/magic-context-dashboard",
			Version:           "0.1.0",
			LockfileVersion:   1,
			ConfigVersion:     1,
			LockSHA256:        strings.Repeat("a", 64),
			PackageJSONSHA256: strings.Repeat("b", 64),
			Target:            Target{OS: "linux", CPU: "arm64", Libc: "glibc"},
		},
		Packages: []Package{
			{
				Key:       "vite",
				Name:      "vite",
				Version:   "6.4.3",
				URL:       "https://registry.npmjs.org/vite/-/vite-6.4.3.tgz",
				Integrity: "sha512-" + base64.StdEncoding.EncodeToString(make([]byte, 64)),
				Dest:      "node_modules/vite",
				Mode:      PackageModeFull,
			},
		},
		InstallScripts: InstallScripts{Policy: InstallScriptPolicy, Packages: []InstallScriptPackage{}},
	}
}

func TestValidateManifestAcceptsCompleteManifest(t *testing.T) {
	if err := ValidateManifest(testManifest()); err != nil {
		t.Fatalf("ValidateManifest: %v", err)
	}
}

func TestValidateManifestRejectsUnpinnedURLAndMissingScriptsList(t *testing.T) {
	manifest := testManifest()
	manifest.Packages[0].URL = "https://example.com/vite/-/vite-6.4.3.tgz"
	manifest.InstallScripts.Packages = nil
	err := ValidateManifest(manifest)
	if err == nil {
		t.Fatal("expected validation failure")
	}
	for _, fragment := range []string{"pinned registry URL", "install_scripts.packages must be a list"} {
		if !strings.Contains(err.Error(), fragment) {
			t.Fatalf("error %q does not mention %q", err, fragment)
		}
	}
}

func TestValidateManifestRejectsPlatformIncompatibleWithTarget(t *testing.T) {
	manifest := testManifest()
	manifest.Packages[0].Platform = &PlatformFilter{OS: []string{"darwin"}, CPU: []string{"x64"}}
	err := ValidateManifest(manifest)
	if err == nil || !strings.Contains(err.Error(), "incompatible with target") {
		t.Fatalf("expected platform incompatibility error, got %v", err)
	}
}

func TestParseManifestRejectsUnknownFieldsAndTrailingData(t *testing.T) {
	valid := `{"schema_version":1,"source":{"name":"a","version":"1","lockfile_version":1,"config_version":1,"lock_sha256":"` + strings.Repeat("a", 64) + `","package_json_sha256":"` + strings.Repeat("b", 64) + `","target":{"os":"linux","cpu":"arm64","libc":"glibc"}},"packages":[{"key":"a","name":"a","version":"1.0.0","url":"https://registry.npmjs.org/a/-/a-1.0.0.tgz","integrity":"sha512-` + base64.StdEncoding.EncodeToString(make([]byte, 64)) + `","dest":"node_modules/a","mode":"full","has_install_script":false}],"install_scripts":{"policy":"never_run","packages":[]}}`
	if _, err := ParseManifest([]byte(valid)); err != nil {
		t.Fatalf("ParseManifest valid: %v", err)
	}
	unknown := strings.Replace(valid, `"schema_version":1`, `"schema_version":1,"extra":true`, 1)
	if _, err := ParseManifest([]byte(unknown)); err == nil {
		t.Fatal("expected unknown field rejection")
	}
	if _, err := ParseManifest([]byte(valid + "{}")); err == nil {
		t.Fatal("expected trailing data rejection")
	}
}

func TestCleanRelativePathRejectsTraversalAndBackslashes(t *testing.T) {
	cases := []string{"", "../escape", "a/../b", "/absolute", "a\\b", "a/./b", "a//b"}
	for _, input := range cases {
		if _, err := CleanRelativePath(input); err == nil {
			t.Fatalf("CleanRelativePath(%q) succeeded unexpectedly", input)
		}
	}
	cleaned, err := CleanRelativePath("packages/dashboard/src/generated/tool-descriptions.json")
	if err != nil || cleaned != "packages/dashboard/src/generated/tool-descriptions.json" {
		t.Fatalf("CleanRelativePath valid: %q, %v", cleaned, err)
	}
}

func TestVerifyFileIntegrityMatchesSha256AndRejectsMismatch(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, "payload")
	if err := os.WriteFile(path, []byte("payload"), 0o660); err != nil {
		t.Fatal(err)
	}
	sum := sha256.Sum256([]byte("payload"))
	integrity := "sha256-" + base64.StdEncoding.EncodeToString(sum[:])
	if err := VerifyFileIntegrity(path, integrity); err != nil {
		t.Fatalf("VerifyFileIntegrity: %v", err)
	}
	bad := "sha256-" + base64.StdEncoding.EncodeToString(make([]byte, 32))
	if err := VerifyFileIntegrity(path, bad); err == nil || !strings.Contains(err.Error(), "integrity mismatch") {
		t.Fatalf("expected mismatch error, got %v", err)
	}
}

func TestPlatformHelpers(t *testing.T) {
	if !MatchesConstraint(nil, "linux") {
		t.Fatal("empty constraint must match")
	}
	if !MatchesConstraint([]string{"linux"}, "linux") || MatchesConstraint([]string{"darwin"}, "linux") {
		t.Fatal("positive constraint mismatch")
	}
	if MatchesConstraint([]string{"linux", "!linux"}, "linux") {
		t.Fatal("negated constraint must exclude target")
	}
	if NameLibcCompatible("pkg-linux-arm64-musl", "glibc") || !NameLibcCompatible("pkg-linux-arm64-gnu", "glibc") {
		t.Fatal("libc compatibility mismatch")
	}
}

func TestRegistryTarballURLUsesScopedBasename(t *testing.T) {
	got, err := RegistryTarballURL("@types/node", "22.20.0")
	if err != nil {
		t.Fatal(err)
	}
	if got != "https://registry.npmjs.org/@types/node/-/node-22.20.0.tgz" {
		t.Fatalf("unexpected URL %q", got)
	}
}
