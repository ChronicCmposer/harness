package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha512"
	"encoding/base64"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

type tarEntry struct {
	name     string
	body     string
	mode     int64
	typeflag byte
}

func buildTarball(t *testing.T, root string, entries []tarEntry) []byte {
	t.Helper()
	var buffer bytes.Buffer
	encoder := gzip.NewWriter(&buffer)
	writer := tar.NewWriter(encoder)
	for _, entry := range entries {
		mode := entry.mode
		if mode == 0 {
			mode = 0o644
		}
		typeflag := entry.typeflag
		if typeflag == 0 {
			typeflag = tar.TypeReg
		}
		name := root + "/" + entry.name
		if entry.name == "" {
			name = root
		}
		header := &tar.Header{
			Name:     name,
			Mode:     mode,
			Typeflag: typeflag,
			Size:     int64(len(entry.body)),
		}
		if typeflag == tar.TypeSymlink {
			header.Linkname = "target"
			header.Size = 0
		}
		if err := writer.WriteHeader(header); err != nil {
			t.Fatal(err)
		}
		if typeflag == tar.TypeReg {
			if _, err := writer.Write([]byte(entry.body)); err != nil {
				t.Fatal(err)
			}
		}
	}
	if err := writer.Close(); err != nil {
		t.Fatal(err)
	}
	if err := encoder.Close(); err != nil {
		t.Fatal(err)
	}
	return buffer.Bytes()
}

func writeTarball(t *testing.T, path string, data []byte) string {
	t.Helper()
	if err := os.WriteFile(path, data, 0o660); err != nil {
		t.Fatal(err)
	}
	sum := sha512.Sum512(data)
	return "sha512-" + base64.StdEncoding.EncodeToString(sum[:])
}

func writeFixtureSource(t *testing.T, outDir string) {
	t.Helper()
	files := map[string]string{
		"packages/dashboard/package.json":                         `{"name":"@cortexkit/magic-context-dashboard","version":"0.1.0"}`,
		"packages/dashboard/vite.config.ts":                       "export default {};\n",
		"packages/dashboard/scripts/generate-config-manifests.ts": "console.log(1);\n",
		"packages/plugin/src/shared/prompt-surface-runtime.ts":    "export const ACTIVE_TOOL_IDS = [];\n",
		"packages/plugin/src/tools/light-descriptions.ts":         "export const X = 1;\n",
	}
	for relative, content := range files {
		path := filepath.Join(outDir, filepath.FromSlash(relative))
		if err := os.MkdirAll(filepath.Dir(path), 0o770); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(path, []byte(content), 0o660); err != nil {
			t.Fatal(err)
		}
	}
}

func fixturePackages() []struct {
	key, name, version, dest, root string
	entries                        []tarEntry
} {
	return []struct {
		key, name, version, dest, root string
		entries                        []tarEntry
	}{
		{"@biomejs/biome", "@biomejs/biome", "2.5.1", "node_modules/@biomejs/biome", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"@biomejs/cli-linux-arm64", "@biomejs/cli-linux-arm64", "2.5.1", "node_modules/@biomejs/cli-linux-arm64", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"@esbuild/linux-arm64", "@esbuild/linux-arm64", "0.25.12", "node_modules/@esbuild/linux-arm64", "babel__core", []tarEntry{{name: "package.json", body: "{}"}, {name: "bin/esbuild", body: "#!/bin/sh\n", mode: 0o755}}},
		{"@rollup/rollup-linux-arm64-gnu", "@rollup/rollup-linux-arm64-gnu", "4.60.3", "node_modules/@rollup/rollup-linux-arm64-gnu", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"@tauri-apps/cli", "@tauri-apps/cli", "2.12.0", "node_modules/@tauri-apps/cli", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"@tauri-apps/cli-linux-arm64-gnu", "@tauri-apps/cli-linux-arm64-gnu", "2.12.0", "node_modules/@tauri-apps/cli-linux-arm64-gnu", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"pi-ai-086", "@earendil-works/pi-ai", "0.86.0", "packages/pi-plugin/node_modules/pi-ai-086", "package", []tarEntry{{name: "dist/models.generated.js", body: "export const MODELS = {};\n"}, {name: "dist/models.js", body: "export function getSupportedThinkingLevels() { return []; }\n"}}},
		{"solid-js", "solid-js", "1.9.5", "node_modules/solid-js", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"typescript", "typescript", "5.8.0", "node_modules/typescript", "package", []tarEntry{{name: "package.json", body: "{}"}}},
		{"vite", "vite", "6.4.3", "node_modules/vite", "package", []tarEntry{{name: "package.json", body: "{}"}, {name: "bin/vite.js", body: "console.log('vite');\n"}}},
		{"vite-plugin-solid", "vite-plugin-solid", "2.11.0", "node_modules/vite-plugin-solid", "package", []tarEntry{{name: "package.json", body: "{}"}}},
	}
}

func buildFixtureManifest(t *testing.T, tarballsDir string) Manifest {
	t.Helper()
	specs := fixturePackages()
	sort.Slice(specs, func(i, j int) bool { return specs[i].key < specs[j].key })
	packages := make([]Package, 0, len(specs))
	for index, spec := range specs {
		data := buildTarball(t, spec.root, spec.entries)
		integrity := writeTarball(t, filepath.Join(tarballsDir, TarballFilename(index)), data)
		url, err := RegistryTarballURL(spec.name, spec.version)
		if err != nil {
			t.Fatal(err)
		}
		packages = append(packages, Package{
			Key:       spec.key,
			Name:      spec.name,
			Version:   spec.version,
			URL:       url,
			Integrity: integrity,
			Dest:      spec.dest,
			Mode:      PackageModeFull,
		})
	}
	manifest := Manifest{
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
		Packages:       packages,
		InstallScripts: InstallScripts{Policy: InstallScriptPolicy, Packages: []InstallScriptPackage{}},
	}
	if err := ValidateManifest(manifest); err != nil {
		t.Fatalf("fixture manifest invalid: %v", err)
	}
	return manifest
}

func TestAssembleExtractsPinnedTarballsOfflineAndPreservesExecutableBits(t *testing.T) {
	tarballsDir := t.TempDir()
	outDir := t.TempDir()
	writeFixtureSource(t, outDir)
	manifest := buildFixtureManifest(t, tarballsDir)
	if err := assemble(tarballsDir, outDir, manifest); err != nil {
		t.Fatalf("assemble: %v", err)
	}
	content, err := os.ReadFile(filepath.Join(outDir, "packages", "pi-plugin", "node_modules", "pi-ai-086", "dist", "models.js"))
	if err != nil {
		t.Fatal(err)
	}
	if string(content) != "export function getSupportedThinkingLevels() { return []; }\n" {
		t.Fatalf("unexpected pi-ai content %q", content)
	}
	info, err := os.Stat(filepath.Join(outDir, "node_modules", "@esbuild", "linux-arm64", "bin", "esbuild"))
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm()&0o111 == 0 {
		t.Fatalf("esbuild binary is not executable: %v", info.Mode())
	}
	if _, err := os.Stat(filepath.Join(outDir, "node_modules", "@esbuild", "linux-arm64", "package.json")); err != nil {
		t.Fatal(err)
	}
}

func TestAssembleRejectsTarballIntegrityMismatch(t *testing.T) {
	tarballsDir := t.TempDir()
	outDir := t.TempDir()
	writeFixtureSource(t, outDir)
	manifest := buildFixtureManifest(t, tarballsDir)
	first := filepath.Join(tarballsDir, TarballFilename(0))
	data, err := os.ReadFile(first)
	if err != nil {
		t.Fatal(err)
	}
	data[len(data)-1] ^= 0xff
	if err := os.WriteFile(first, data, 0o660); err != nil {
		t.Fatal(err)
	}
	err = assemble(tarballsDir, outDir, manifest)
	if err == nil || !strings.Contains(err.Error(), "integrity mismatch") {
		t.Fatalf("expected integrity mismatch error, got %v", err)
	}
}

func TestExtractPackageUsesLastDuplicateEntryAndRejectsLinks(t *testing.T) {
	dir := t.TempDir()
	tarball := filepath.Join(dir, "duplicate.tgz")
	data := buildTarball(t, "package", []tarEntry{
		{name: "file.txt", body: "first"},
		{name: "file.txt", body: "second"},
	})
	if err := os.WriteFile(tarball, data, 0o660); err != nil {
		t.Fatal(err)
	}
	destination := filepath.Join(dir, "out")
	if err := extractPackage(tarball, destination, "duplicate"); err != nil {
		t.Fatalf("extractPackage duplicate: %v", err)
	}
	content, err := os.ReadFile(filepath.Join(destination, "file.txt"))
	if err != nil {
		t.Fatal(err)
	}
	if string(content) != "second" {
		t.Fatalf("expected last duplicate entry to win, got %q", content)
	}
	linkTarball := filepath.Join(dir, "link.tgz")
	linkData := buildTarball(t, "package", []tarEntry{{name: "link", typeflag: tar.TypeSymlink}})
	if err := os.WriteFile(linkTarball, linkData, 0o660); err != nil {
		t.Fatal(err)
	}
	if err := extractPackage(linkTarball, filepath.Join(dir, "link-out"), "link"); err == nil || !strings.Contains(err.Error(), "unsupported tarball entry") {
		t.Fatalf("expected symlink rejection, got %v", err)
	}
}

func TestSplitTarballEntryRejectsTraversal(t *testing.T) {
	cases := []string{"", "/absolute", "package/../../escape", "packages\\file"}
	for _, input := range cases {
		if _, _, err := splitTarballEntry(input); err == nil {
			t.Fatalf("splitTarballEntry(%q) succeeded unexpectedly", input)
		}
	}
	root, rest, err := splitTarballEntry("babel__core/index.d.ts")
	if err != nil || root != "babel__core" || rest != "index.d.ts" {
		t.Fatalf("splitTarballEntry valid: %q %q %v", root, rest, err)
	}
}

func TestValidateStagedTreeReportsMissingFile(t *testing.T) {
	dir := t.TempDir()
	if err := validateStagedTree(dir); err == nil || !strings.Contains(err.Error(), "missing") {
		t.Fatalf("expected missing file error, got %v", err)
	}
}
