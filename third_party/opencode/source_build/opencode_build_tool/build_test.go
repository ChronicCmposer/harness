package main

import (
	"bytes"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

func writeTestFile(t *testing.T, filePath, content string, perm os.FileMode) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(filePath), 0o755); err != nil {
		t.Fatalf("mkdir %s: %v", filepath.Dir(filePath), err)
	}
	if err := os.WriteFile(filePath, []byte(content), perm); err != nil {
		t.Fatalf("write %s: %v", filePath, err)
	}
}

func writePackageJSON(t *testing.T, filePath, name, version string) {
	t.Helper()
	writeTestFile(t, filePath, fmt.Sprintf("{\"name\":%q,\"version\":%q}\n", name, version), 0o644)
}

func writeManifestForDir(t *testing.T, root, manifestPath string) {
	t.Helper()
	entries := []string{}
	err := filepath.WalkDir(root, func(current string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if entry.IsDir() {
			return nil
		}
		rel, err := filepath.Rel(root, current)
		if err != nil {
			return err
		}
		entries = append(entries, filepath.ToSlash(rel)+"\t"+current)
		return nil
	})
	if err != nil {
		t.Fatalf("walk %s: %v", root, err)
	}
	sort.Strings(entries)
	writeTestFile(t, manifestPath, strings.Join(entries, "\n")+"\n", 0o644)
}

func writeRequiredSourceFiles(t *testing.T, root string) {
	t.Helper()
	writePackageJSON(t, filepath.Join(root, "package.json"), "opencode", "2.6.6")
	writePackageJSON(t, filepath.Join(root, "packages", "cli", "package.json"), "@opencode/cli", "2.6.6")
	writePackageJSON(t, filepath.Join(root, "packages", "core", "package.json"), "@opencode/core", "2.6.6")
	writeTestFile(t, filepath.Join(root, "packages", "cli", "script", "build.ts"), "committed build script\n", 0o644)
	writeTestFile(t, filepath.Join(root, "packages", "cli", "script", "opencode-pty.ts"), "pty\n", 0o644)
	writeTestFile(t, filepath.Join(root, "packages", "cli", "script", "app-assets.ts"), "assets\n", 0o644)
	writeTestFile(t, filepath.Join(root, "packages", "cli", "script", "verify-artifact.ts"), "verify\n", 0o644)
	writeTestFile(t, filepath.Join(root, "packages", "cli", "src", "version.ts"), "version\n", 0o644)
	writeTestFile(t, filepath.Join(root, "packages", "core", "script", "models-snapshot.ts"), "snapshot\n", 0o644)
	writeTestFile(t, filepath.Join(root, "script", "native-arch.ts"), "native\n", 0o644)
}

func populateStagedNodeModules(t *testing.T, root, omit string) {
	t.Helper()
	packages := []struct {
		rel     string
		name    string
		version string
	}{
		{"node_modules/@opencode/pty/package.json", "@opencode/pty", "0.6.1"},
		{"node_modules/@opencode/pty-linux-arm64-gnu/package.json", "@opencode/pty-linux-arm64-gnu", "0.6.1"},
		{"node_modules/@parcel/watcher-linux-arm64-glibc/package.json", "@parcel/watcher-linux-arm64-glibc", "2.5.1"},
		{"node_modules/@number0/iroh-linux-arm64-gnu/package.json", "@number0/iroh-linux-arm64-gnu", "0.1.0"},
		{"node_modules/@opencode/script/package.json", "@opencode/script", "2.6.6"},
		{"node_modules/@opentui/solid/package.json", "@opentui/solid", "0.9.18"},
		{"node_modules/semver/package.json", "semver", "7.7.4"},
	}
	for _, pkg := range packages {
		if pkg.rel == omit {
			continue
		}
		writePackageJSON(t, filepath.Join(root, filepath.FromSlash(pkg.rel)), pkg.name, pkg.version)
	}
	ptyBinary := "node_modules/@opencode/pty-linux-arm64-gnu/bin/opencode-pty"
	if ptyBinary != omit {
		writeTestFile(t, filepath.Join(root, filepath.FromSlash(ptyBinary)), "pty-binary", 0o755)
	}
}

func copyTestTree(t *testing.T, source, target string) {
	t.Helper()
	err := filepath.WalkDir(source, func(current string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		rel, err := filepath.Rel(source, current)
		if err != nil {
			return err
		}
		targetPath := filepath.Join(target, rel)
		if entry.IsDir() {
			return os.MkdirAll(targetPath, 0o755)
		}
		info, err := entry.Info()
		if err != nil {
			return err
		}
		data, err := os.ReadFile(current)
		if err != nil {
			return err
		}
		writeTestFile(t, targetPath, string(data), info.Mode().Perm())
		return nil
	})
	if err != nil {
		t.Fatalf("copy tree %s -> %s: %v", source, target, err)
	}
}

func flagValue(args []string, name string) string {
	for index := 0; index+1 < len(args); index++ {
		if args[index] == name {
			return args[index+1]
		}
	}
	return ""
}

func environmentMap(env []string) map[string]string {
	result := map[string]string{}
	for _, entry := range env {
		parts := strings.SplitN(entry, "=", 2)
		value := ""
		if len(parts) == 2 {
			value = parts[1]
		}
		result[parts[0]] = value
	}
	return result
}

type buildFixture struct {
	root            string
	sourceRoot      string
	overlayRoot     string
	sourceManifest  string
	overlayManifest string
	npmManifest     string
	tarballsDir     string
	assemblerPath   string
	bunPath         string
	outPath         string
}

func newBuildFixture(t *testing.T) buildFixture {
	t.Helper()
	root := t.TempDir()
	sourceRoot := filepath.Join(root, "source")
	overlayRoot := filepath.Join(root, "overlay")
	writeRequiredSourceFiles(t, sourceRoot)
	writeTestFile(t, filepath.Join(overlayRoot, "packages", "cli", "script", "build.ts"), "committed build script\n", 0o644)
	sourceManifest := filepath.Join(root, "source.manifest")
	overlayManifest := filepath.Join(root, "overlay.manifest")
	writeManifestForDir(t, sourceRoot, sourceManifest)
	writeManifestForDir(t, overlayRoot, overlayManifest)
	npmManifest := filepath.Join(root, "npm.lock.json")
	writeTestFile(t, npmManifest, "{}\n", 0o644)
	tarballsDir := filepath.Join(root, "npm-tarballs")
	if err := os.MkdirAll(tarballsDir, 0o755); err != nil {
		t.Fatalf("mkdir tarballs: %v", err)
	}
	return buildFixture{
		root:            root,
		sourceRoot:      sourceRoot,
		overlayRoot:     overlayRoot,
		sourceManifest:  sourceManifest,
		overlayManifest: overlayManifest,
		npmManifest:     npmManifest,
		tarballsDir:     tarballsDir,
		assemblerPath:   filepath.Join(root, "fake-assembler"),
		bunPath:         filepath.Join(root, "fake-bun"),
		outPath:         filepath.Join(root, "out", "opencode"),
	}
}

func (fixture buildFixture) options(run Runner) BuildOptions {
	return BuildOptions{
		SourceManifestPath:  fixture.sourceManifest,
		OverlayManifestPath: fixture.overlayManifest,
		TarballsDir:         fixture.tarballsDir,
		NpmManifestPath:     fixture.npmManifest,
		AssemblerPath:       fixture.assemblerPath,
		BunPath:             fixture.bunPath,
		OutPath:             fixture.outPath,
		ExpectVersion:       "2.6.6",
		Target:              targetLinuxArm64,
		Run:                 run,
	}
}

func TestBuildRunsPinnedAssemblerAndOfflineBunBuild(t *testing.T) {
	fixture := newBuildFixture(t)
	t.Setenv("TMPDIR", t.TempDir())
	var assemblerCommand Command
	var bunCommand Command
	run := func(command Command) (CommandOutput, error) {
		switch command.Path {
		case fixture.assemblerPath:
			assemblerCommand = command
			source := flagValue(command.Args, "--source")
			out := flagValue(command.Args, "--out")
			if source == "" || out == "" {
				return CommandOutput{}, errors.New("missing assembler paths")
			}
			copyTestTree(t, source, out)
			populateStagedNodeModules(t, out, "")
			return CommandOutput{Stdout: []byte("assembled offline node_modules\n")}, nil
		case fixture.bunPath:
			bunCommand = command
			outdir := ""
			for _, arg := range command.Args {
				if strings.HasPrefix(arg, "--outdir=") {
					outdir = strings.TrimPrefix(arg, "--outdir=")
				}
			}
			if outdir == "" {
				return CommandOutput{}, errors.New("missing outdir")
			}
			coreDir := filepath.Join(outdir, "cli-linux-arm64")
			writeSyntheticELF(t, filepath.Join(coreDir, "bin", "opencode"), 183, 2, 1)
			writePackageJSONWithPlatform(t, filepath.Join(coreDir, "package.json"), "@opencode/cli-linux-arm64", "2.6.6")
			return CommandOutput{}, nil
		default:
			return CommandOutput{}, fmt.Errorf("unexpected command %s", command.Path)
		}
	}
	if err := Build(fixture.options(run)); err != nil {
		t.Fatalf("Build: %v", err)
	}
	if err := verifyELF(fixture.outPath); err != nil {
		t.Fatalf("output ELF: %v", err)
	}
	info, err := os.Stat(fixture.outPath)
	if err != nil {
		t.Fatalf("stat output: %v", err)
	}
	if info.Mode().Perm()&0o111 == 0 {
		t.Fatalf("output binary is not executable: %v", info.Mode())
	}
	assemblerEnv := environmentMap(assemblerCommand.Env)
	if assemblerEnv["PATH"] != "/nonexistent" || assemblerEnv["HOME"] == "" || assemblerEnv["TMPDIR"] == "" {
		t.Fatalf("assembler env not sanitized: %v", assemblerEnv)
	}
	if _, ok := assemblerEnv["BUN_COMPILE_RELEASE"]; ok {
		t.Fatalf("assembler env leaks BUN_COMPILE_RELEASE: %v", assemblerEnv)
	}
	if len(assemblerCommand.Args) != 8 {
		t.Fatalf("assembler args = %v", assemblerCommand.Args)
	}
	if flagValue(bunCommand.Args, "--outdir") != "" {
		t.Fatalf("unexpected --outdir form in bun args: %v", bunCommand.Args)
	}
	expectedPrefix := []string{"run", "script/build.ts", "--single", "--skip-install", "--skip-web-ui", "--skip-ripgrep"}
	if len(bunCommand.Args) != len(expectedPrefix)+1 {
		t.Fatalf("bun args = %v", bunCommand.Args)
	}
	for index, expected := range expectedPrefix {
		if bunCommand.Args[index] != expected {
			t.Fatalf("bun args[%d] = %q, expected %q", index, bunCommand.Args[index], expected)
		}
	}
	if !strings.HasPrefix(bunCommand.Args[len(bunCommand.Args)-1], "--outdir=") {
		t.Fatalf("bun args missing --outdir: %v", bunCommand.Args)
	}
	if !strings.HasSuffix(bunCommand.Dir, filepath.Join("staged", "packages", "cli")) {
		t.Fatalf("bun working directory = %s", bunCommand.Dir)
	}
	if len(bunCommand.Env) != 15 {
		t.Fatalf("bun env has %d entries, expected 15: %v", len(bunCommand.Env), bunCommand.Env)
	}
	bunEnv := environmentMap(bunCommand.Env)
	expectedEnv := map[string]string{
		"PATH":                  "/nonexistent",
		"NO_COLOR":              "1",
		"CI":                    "1",
		"BUN_DISABLE_TELEMETRY": "1",
		"DO_NOT_TRACK":          "1",
		"OPENCODE_TARGET":       "linux-arm64",
		"OPENCODE_VERSION":      "2.6.6",
		"OPENCODE_CHANNEL":      "latest",
		"HTTP_PROXY":            "http://127.0.0.1:9",
		"HTTPS_PROXY":           "http://127.0.0.1:9",
		"ALL_PROXY":             "http://127.0.0.1:9",
		"NO_PROXY":              "",
	}
	for key, expected := range expectedEnv {
		if bunEnv[key] != expected {
			t.Fatalf("bun env %s = %q, expected %q", key, bunEnv[key], expected)
		}
	}
	for _, key := range []string{"HOME", "TMPDIR", "BUN_INSTALL_CACHE_DIR"} {
		if bunEnv[key] == "" {
			t.Fatalf("bun env missing %s: %v", key, bunEnv)
		}
	}
	for _, forbidden := range []string{"BUN_COMPILE_RELEASE", "BUN_BE_BUN"} {
		if _, ok := bunEnv[forbidden]; ok {
			t.Fatalf("bun env must not set %s: %v", forbidden, bunEnv)
		}
	}
}

func TestBuildRejectsNonzeroBunExit(t *testing.T) {
	fixture := newBuildFixture(t)
	t.Setenv("TMPDIR", t.TempDir())
	run := func(command Command) (CommandOutput, error) {
		if command.Path == fixture.assemblerPath {
			source := flagValue(command.Args, "--source")
			out := flagValue(command.Args, "--out")
			copyTestTree(t, source, out)
			populateStagedNodeModules(t, out, "")
			return CommandOutput{}, nil
		}
		if command.Path == fixture.bunPath {
			return CommandOutput{Stderr: []byte("compile failed: simulated error\n")}, errors.New("exit status 1")
		}
		return CommandOutput{}, fmt.Errorf("unexpected command %s", command.Path)
	}
	err := Build(fixture.options(run))
	if err == nil {
		t.Fatal("Build succeeded, expected bun failure")
	}
	if !strings.Contains(err.Error(), "bun source build") || !strings.Contains(err.Error(), "compile failed") {
		t.Fatalf("unexpected error: %v", err)
	}
	if _, statErr := os.Stat(fixture.outPath); !errors.Is(statErr, os.ErrNotExist) {
		t.Fatalf("output exists after failed build: %v", statErr)
	}
}

func TestBuildRejectsBUNCompileRelease(t *testing.T) {
	fixture := newBuildFixture(t)
	t.Setenv("BUN_COMPILE_RELEASE", "bun-v1.4.4")
	err := Build(fixture.options(nil))
	if err == nil || !strings.Contains(err.Error(), "BUN_COMPILE_RELEASE") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestBuildRejectsUnsupportedTarget(t *testing.T) {
	fixture := newBuildFixture(t)
	options := fixture.options(nil)
	options.Target = "linux-x64"
	err := Build(options)
	if err == nil || !strings.Contains(err.Error(), "unsupported OpenCode build target") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestCopySourceManifestRejectsMissingFile(t *testing.T) {
	root := t.TempDir()
	manifest := filepath.Join(root, "manifest.txt")
	missing := filepath.Join(root, "does-not-exist")
	writeTestFile(t, manifest, "src/missing.txt\t"+missing+"\n", 0o644)
	err := copySourceFromManifest(manifest, filepath.Join(root, "out"))
	if err == nil || !strings.Contains(err.Error(), "source manifest entry src/missing.txt") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestLoadPathManifestRejectsTraversalAndDuplicates(t *testing.T) {
	root := t.TempDir()
	traversal := filepath.Join(root, "traversal.txt")
	writeTestFile(t, traversal, "../escape\t/somewhere\n", 0o644)
	if _, err := loadPathManifest(traversal); err == nil || !strings.Contains(err.Error(), "unsafe relative path") {
		t.Fatalf("expected traversal rejection, got %v", err)
	}
	duplicate := filepath.Join(root, "duplicate.txt")
	writeTestFile(t, duplicate, "a.txt\t/one\na.txt\t/two\n", 0o644)
	if _, err := loadPathManifest(duplicate); err == nil || !strings.Contains(err.Error(), "duplicate entry") {
		t.Fatalf("expected duplicate rejection, got %v", err)
	}
	malformed := filepath.Join(root, "malformed.txt")
	writeTestFile(t, malformed, "missing-tab\n", 0o644)
	if _, err := loadPathManifest(malformed); err == nil || !strings.Contains(err.Error(), "malformed") {
		t.Fatalf("expected malformed rejection, got %v", err)
	}
}

func TestVerifyOverlayRejectsStaleAndMissingFiles(t *testing.T) {
	root := t.TempDir()
	stagedRoot := filepath.Join(root, "staged")
	overlayRoot := filepath.Join(root, "overlay")
	writeTestFile(t, filepath.Join(stagedRoot, "packages", "cli", "script", "build.ts"), "old script\n", 0o644)
	writeTestFile(t, filepath.Join(overlayRoot, "packages", "cli", "script", "build.ts"), "new script\n", 0o644)
	manifest := filepath.Join(root, "overlay.manifest")
	writeManifestForDir(t, overlayRoot, manifest)
	err := verifyOverlayInstalled(stagedRoot, manifest)
	if err == nil || !strings.Contains(err.Error(), "is stale") {
		t.Fatalf("unexpected stale overlay error: %v", err)
	}
	writeTestFile(t, filepath.Join(stagedRoot, "packages", "cli", "script", "build.ts"), "new script\n", 0o644)
	if err := verifyOverlayInstalled(stagedRoot, manifest); err != nil {
		t.Fatalf("matching overlay rejected: %v", err)
	}
	if err := os.Remove(filepath.Join(stagedRoot, "packages", "cli", "script", "build.ts")); err != nil {
		t.Fatalf("remove overlay file: %v", err)
	}
	err = verifyOverlayInstalled(stagedRoot, manifest)
	if err == nil || !strings.Contains(err.Error(), "is not installed") {
		t.Fatalf("unexpected missing overlay error: %v", err)
	}
}

func TestValidateStagedTreeReportsMissingPackage(t *testing.T) {
	root := t.TempDir()
	writeRequiredSourceFiles(t, root)
	populateStagedNodeModules(t, root, "")
	if err := validateStagedTree(root); err != nil {
		t.Fatalf("valid staged tree rejected: %v", err)
	}
	missing := filepath.Join(root, "node_modules", "@opencode", "pty-linux-arm64-gnu", "package.json")
	if err := os.Remove(missing); err != nil {
		t.Fatalf("remove package: %v", err)
	}
	err := validateStagedTree(root)
	if err == nil || !strings.Contains(err.Error(), "required staged input is missing: node_modules/@opencode/pty-linux-arm64-gnu/package.json") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestPublishBinaryRejectsUnexpectedOutput(t *testing.T) {
	root := t.TempDir()
	distDir := filepath.Join(root, "dist")
	coreDir := filepath.Join(distDir, "cli-linux-arm64")
	writeSyntheticELF(t, filepath.Join(coreDir, "bin", "opencode"), 183, 2, 1)
	writePackageJSONWithPlatform(t, filepath.Join(coreDir, "package.json"), "@opencode/cli-linux-arm64", "2.6.6")
	if err := publishBinary(distDir, filepath.Join(root, "out", "opencode"), "2.6.6"); err != nil {
		t.Fatalf("publishBinary: %v", err)
	}
	writeTestFile(t, filepath.Join(coreDir, "extra.txt"), "extra\n", 0o644)
	err := publishBinary(distDir, filepath.Join(root, "out", "other"), "2.6.6")
	if err == nil || !strings.Contains(err.Error(), "unexpected entries") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestRunRejectsBadFlagsAndSubcommands(t *testing.T) {
	root := t.TempDir()
	manifest := filepath.Join(root, "source.manifest")
	writeTestFile(t, manifest, "a.txt\t"+filepath.Join(root, "missing")+"\n", 0o644)
	cases := []struct {
		name string
		args []string
		code int
	}{
		{"empty", nil, 2},
		{"unknown-subcommand", []string{"nope"}, 2},
		{"build-unknown-flag", []string{"build", "--unknown"}, 2},
		{"smoke-unknown-flag", []string{"smoke", "--unknown"}, 2},
		{"build-missing-source", []string{"build", "--source-manifest", manifest}, 1},
	}
	for _, testCase := range cases {
		t.Run(testCase.name, func(t *testing.T) {
			var stdout, stderr bytes.Buffer
			if code := run(testCase.args, &stdout, &stderr); code != testCase.code {
				t.Fatalf("run(%v) = %d, expected %d; stderr=%s", testCase.args, code, testCase.code, stderr.String())
			}
		})
	}
}
