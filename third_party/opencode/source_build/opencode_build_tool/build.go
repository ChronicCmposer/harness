package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"sort"
	"strings"
)

type Command struct {
	Path string
	Args []string
	Dir  string
	Env  []string
}

type CommandOutput struct {
	Stdout []byte
	Stderr []byte
}

type Runner func(command Command) (CommandOutput, error)

type BuildOptions struct {
	SourceManifestPath  string
	OverlayManifestPath string
	TarballsDir         string
	NpmManifestPath     string
	AssemblerPath       string
	BunPath             string
	OutPath             string
	ExpectVersion       string
	Target              string
	Run                 Runner
}

type SmokeOptions struct {
	BinaryPath       string
	ExpectVersion    string
	ExpectBunVersion string
	ReportPath       string
	Run              Runner
}

type manifestEntry struct {
	Rel  string
	Path string
}

type packageMetadata struct {
	Name    string   `json:"name"`
	Version string   `json:"version"`
	OS      []string `json:"os"`
	CPU     []string `json:"cpu"`
}

const (
	targetLinuxArm64  = "linux-arm64"
	elfMachineAarch64 = 183
)

func defaultRunner(command Command) (CommandOutput, error) {
	process := exec.Command(command.Path, command.Args...)
	process.Dir = command.Dir
	process.Env = command.Env
	var stdout, stderr bytes.Buffer
	process.Stdout = &stdout
	process.Stderr = &stderr
	err := process.Run()
	return CommandOutput{Stdout: stdout.Bytes(), Stderr: stderr.Bytes()}, err
}

func commandError(action string, err error, output CommandOutput) error {
	detail := strings.TrimSpace(string(output.Stderr))
	if detail == "" {
		detail = strings.TrimSpace(string(output.Stdout))
	}
	if len(detail) > 8192 {
		detail = detail[len(detail)-8192:]
	}
	if detail == "" {
		return fmt.Errorf("%s: %w", action, err)
	}
	return fmt.Errorf("%s: %w: %s", action, err, detail)
}

func validateBuildOptions(options BuildOptions) error {
	if options.SourceManifestPath == "" {
		return errors.New("source manifest is required")
	}
	if options.OverlayManifestPath == "" {
		return errors.New("overlay manifest is required")
	}
	if options.TarballsDir == "" {
		return errors.New("tarballs directory is required")
	}
	if options.NpmManifestPath == "" {
		return errors.New("npm manifest is required")
	}
	if options.AssemblerPath == "" {
		return errors.New("assembler path is required")
	}
	if options.BunPath == "" {
		return errors.New("bun path is required")
	}
	if options.OutPath == "" {
		return errors.New("output path is required")
	}
	if options.ExpectVersion == "" {
		return errors.New("expected version is required")
	}
	if options.Target != targetLinuxArm64 {
		return fmt.Errorf("unsupported OpenCode build target %q, expected %q", options.Target, targetLinuxArm64)
	}
	return nil
}

func validateRelativePath(rel string) error {
	if rel == "" || strings.ContainsRune(rel, '\x00') || strings.Contains(rel, "\\") || strings.HasPrefix(rel, "/") {
		return fmt.Errorf("unsafe relative path %q", rel)
	}
	if path.Clean(rel) != rel || rel == "." || rel == ".." || strings.HasPrefix(rel, "../") {
		return fmt.Errorf("unsafe relative path %q", rel)
	}
	for _, part := range strings.Split(rel, "/") {
		if part == "" || part == "." || part == ".." {
			return fmt.Errorf("unsafe relative path %q", rel)
		}
	}
	return nil
}

func loadPathManifest(manifestPath string) ([]manifestEntry, error) {
	data, err := os.ReadFile(manifestPath)
	if err != nil {
		return nil, fmt.Errorf("read manifest %s: %w", manifestPath, err)
	}
	entries := []manifestEntry{}
	seen := map[string]bool{}
	for index, line := range strings.Split(string(data), "\n") {
		if line == "" {
			continue
		}
		parts := strings.Split(line, "\t")
		if len(parts) != 2 || parts[0] == "" || parts[1] == "" {
			return nil, fmt.Errorf("manifest %s line %d is malformed: %q", manifestPath, index+1, line)
		}
		rel := parts[0]
		if err := validateRelativePath(rel); err != nil {
			return nil, fmt.Errorf("manifest %s line %d: %w", manifestPath, index+1, err)
		}
		if seen[rel] {
			return nil, fmt.Errorf("manifest %s contains duplicate entry %q", manifestPath, rel)
		}
		seen[rel] = true
		entries = append(entries, manifestEntry{Rel: rel, Path: parts[1]})
	}
	if len(entries) == 0 {
		return nil, fmt.Errorf("manifest %s is empty", manifestPath)
	}
	sort.Slice(entries, func(i, j int) bool {
		return entries[i].Rel < entries[j].Rel
	})
	return entries, nil
}

func copySourceFromManifest(manifestPath, outRoot string) error {
	entries, err := loadPathManifest(manifestPath)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		info, err := os.Stat(entry.Path)
		if err != nil {
			return fmt.Errorf("source manifest entry %s: %w", entry.Rel, err)
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("source manifest entry %s is not a regular file: %s", entry.Rel, entry.Path)
		}
		target := filepath.Join(outRoot, filepath.FromSlash(entry.Rel))
		if err := os.MkdirAll(filepath.Dir(target), 0o755); err != nil {
			return fmt.Errorf("create source directory for %s: %w", entry.Rel, err)
		}
		perm := info.Mode().Perm()
		if perm == 0 {
			perm = 0o644
		}
		if err := copyFile(entry.Path, target, perm); err != nil {
			return fmt.Errorf("copy source input %s: %w", entry.Rel, err)
		}
	}
	return nil
}

func copyFile(source, target string, perm os.FileMode) error {
	input, err := os.Open(source)
	if err != nil {
		return err
	}
	defer input.Close()
	output, err := os.OpenFile(target, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	_, copyErr := io.Copy(output, input)
	closeErr := output.Close()
	if copyErr != nil {
		return copyErr
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Chmod(target, perm)
}

func readPackageMetadata(filePath string) (packageMetadata, error) {
	data, err := os.ReadFile(filePath)
	if err != nil {
		return packageMetadata{}, err
	}
	var metadata packageMetadata
	if err := json.Unmarshal(data, &metadata); err != nil {
		return packageMetadata{}, fmt.Errorf("parse %s: %w", filePath, err)
	}
	if metadata.Name == "" {
		return packageMetadata{}, fmt.Errorf("%s is missing name", filePath)
	}
	return metadata, nil
}

func verifySourcePackage(root, expectVersion string) error {
	rootPackage, err := readPackageMetadata(filepath.Join(root, "package.json"))
	if err != nil {
		return fmt.Errorf("read staged OpenCode package.json: %w", err)
	}
	if rootPackage.Name != "opencode" || rootPackage.Version != expectVersion {
		return fmt.Errorf("staged OpenCode package is %s@%s, expected opencode@%s", rootPackage.Name, rootPackage.Version, expectVersion)
	}
	cliPackage, err := readPackageMetadata(filepath.Join(root, "packages", "cli", "package.json"))
	if err != nil {
		return fmt.Errorf("read staged CLI package.json: %w", err)
	}
	if cliPackage.Name != "@opencode/cli" || cliPackage.Version != expectVersion {
		return fmt.Errorf("staged CLI package is %s@%s, expected @opencode/cli@%s", cliPackage.Name, cliPackage.Version, expectVersion)
	}
	return nil
}

func sha256File(filePath string) (string, error) {
	file, err := os.Open(filePath)
	if err != nil {
		return "", err
	}
	defer file.Close()
	digest := sha256.New()
	if _, err := io.Copy(digest, file); err != nil {
		return "", err
	}
	return hex.EncodeToString(digest.Sum(nil)), nil
}

func verifyOverlayInstalled(root, overlayManifestPath string) error {
	entries, err := loadPathManifest(overlayManifestPath)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		expectedInfo, err := os.Stat(entry.Path)
		if err != nil {
			return fmt.Errorf("overlay input %s: %w", entry.Rel, err)
		}
		if !expectedInfo.Mode().IsRegular() {
			return fmt.Errorf("overlay input %s is not a regular file: %s", entry.Rel, entry.Path)
		}
		expectedHash, err := sha256File(entry.Path)
		if err != nil {
			return fmt.Errorf("hash overlay input %s: %w", entry.Rel, err)
		}
		target := filepath.Join(root, filepath.FromSlash(entry.Rel))
		targetInfo, err := os.Stat(target)
		if err != nil {
			return fmt.Errorf("overlay file %s is not installed in staged source: %w", entry.Rel, err)
		}
		if !targetInfo.Mode().IsRegular() {
			return fmt.Errorf("overlay file %s in staged source is not a regular file", entry.Rel)
		}
		actualHash, err := sha256File(target)
		if err != nil {
			return fmt.Errorf("hash staged overlay file %s: %w", entry.Rel, err)
		}
		if actualHash != expectedHash {
			return fmt.Errorf("staged overlay file %s is stale: expected sha256 %s, got %s", entry.Rel, expectedHash, actualHash)
		}
	}
	return nil
}

func validateStagedTree(root string) error {
	requiredFiles := []string{
		"packages/cli/script/build.ts",
		"packages/cli/script/opencode-pty.ts",
		"packages/cli/script/app-assets.ts",
		"packages/cli/script/verify-artifact.ts",
		"packages/cli/src/version.ts",
		"packages/core/package.json",
		"packages/core/script/models-snapshot.ts",
		"script/native-arch.ts",
		"node_modules/@opencode/pty/package.json",
		"node_modules/@opencode/pty-linux-arm64-gnu/package.json",
		"node_modules/@opencode/pty-linux-arm64-gnu/bin/opencode-pty",
		"node_modules/@parcel/watcher-linux-arm64-glibc/package.json",
		"node_modules/@number0/iroh-linux-arm64-gnu/package.json",
		"node_modules/@opencode/script/package.json",
		"node_modules/@opentui/solid/package.json",
		"node_modules/semver/package.json",
	}
	for _, rel := range requiredFiles {
		target := filepath.Join(root, filepath.FromSlash(rel))
		info, err := os.Stat(target)
		if err != nil {
			if errors.Is(err, os.ErrNotExist) {
				return fmt.Errorf("required staged input is missing: %s", rel)
			}
			return fmt.Errorf("required staged input %s: %w", rel, err)
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("required staged input %s is not a regular file", rel)
		}
	}
	expectedPackages := []struct {
		rel  string
		name string
	}{
		{"node_modules/@opencode/pty/package.json", "@opencode/pty"},
		{"node_modules/@opencode/pty-linux-arm64-gnu/package.json", "@opencode/pty-linux-arm64-gnu"},
		{"node_modules/@parcel/watcher-linux-arm64-glibc/package.json", "@parcel/watcher-linux-arm64-glibc"},
		{"node_modules/@number0/iroh-linux-arm64-gnu/package.json", "@number0/iroh-linux-arm64-gnu"},
		{"node_modules/@opencode/script/package.json", "@opencode/script"},
		{"node_modules/@opentui/solid/package.json", "@opentui/solid"},
		{"node_modules/semver/package.json", "semver"},
	}
	for _, expected := range expectedPackages {
		metadata, err := readPackageMetadata(filepath.Join(root, filepath.FromSlash(expected.rel)))
		if err != nil {
			return fmt.Errorf("read staged package %s: %w", expected.rel, err)
		}
		if metadata.Name != expected.name {
			return fmt.Errorf("staged package %s is %q, expected %q", expected.rel, metadata.Name, expected.name)
		}
	}
	return nil
}

func verifyELF(filePath string) error {
	file, err := os.Open(filePath)
	if err != nil {
		return err
	}
	defer file.Close()
	header := make([]byte, 64)
	if _, err := io.ReadFull(file, header); err != nil {
		return fmt.Errorf("read ELF header: %w", err)
	}
	if !bytes.Equal(header[:4], []byte{0x7f, 'E', 'L', 'F'}) {
		return fmt.Errorf("%s is not an ELF file", filePath)
	}
	if header[4] != 2 {
		return fmt.Errorf("%s is not a 64-bit ELF file (class %d)", filePath, header[4])
	}
	if header[5] != 1 {
		return fmt.Errorf("%s is not a little-endian ELF file (data %d)", filePath, header[5])
	}
	machine := binary.LittleEndian.Uint16(header[18:20])
	if machine != elfMachineAarch64 {
		return fmt.Errorf("%s ELF machine is %d, expected aarch64 (%d)", filePath, machine, elfMachineAarch64)
	}
	return nil
}

func publishBinary(distDir, outPath, expectVersion string) error {
	coreDir := filepath.Join(distDir, "cli-linux-arm64")
	verifyEntries := func(dir string, expected []string) error {
		entries, err := os.ReadDir(dir)
		if err != nil {
			return err
		}
		names := make([]string, len(entries))
		for index, entry := range entries {
			names[index] = entry.Name()
		}
		sort.Strings(names)
		if len(names) != len(expected) {
			return fmt.Errorf("unexpected entries in %s: %v", dir, names)
		}
		for index := range expected {
			if names[index] != expected[index] {
				return fmt.Errorf("unexpected entries in %s: %v", dir, names)
			}
		}
		return nil
	}
	if err := verifyEntries(distDir, []string{"cli-linux-arm64"}); err != nil {
		return fmt.Errorf("OpenCode build output: %w", err)
	}
	if err := verifyEntries(coreDir, []string{"bin", "package.json"}); err != nil {
		return fmt.Errorf("OpenCode build output: %w", err)
	}
	binDir := filepath.Join(coreDir, "bin")
	if err := verifyEntries(binDir, []string{"opencode"}); err != nil {
		return fmt.Errorf("OpenCode build output: %w", err)
	}
	metadata, err := readPackageMetadata(filepath.Join(coreDir, "package.json"))
	if err != nil {
		return fmt.Errorf("read OpenCode output package.json: %w", err)
	}
	if metadata.Name != "@opencode/cli-linux-arm64" || metadata.Version != expectVersion {
		return fmt.Errorf("OpenCode output package is %s@%s, expected @opencode/cli-linux-arm64@%s", metadata.Name, metadata.Version, expectVersion)
	}
	if len(metadata.OS) != 1 || metadata.OS[0] != "linux" || len(metadata.CPU) != 1 || metadata.CPU[0] != "arm64" {
		return fmt.Errorf("OpenCode output platform is os=%v cpu=%v, expected linux/arm64", metadata.OS, metadata.CPU)
	}
	binaryPath := filepath.Join(binDir, "opencode")
	if err := verifyELF(binaryPath); err != nil {
		return fmt.Errorf("OpenCode output binary: %w", err)
	}
	if err := os.MkdirAll(filepath.Dir(outPath), 0o755); err != nil {
		return fmt.Errorf("create output directory: %w", err)
	}
	input, err := os.Open(binaryPath)
	if err != nil {
		return err
	}
	defer input.Close()
	output, err := os.OpenFile(outPath, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o755)
	if err != nil {
		return err
	}
	_, copyErr := io.Copy(output, input)
	closeErr := output.Close()
	if copyErr != nil {
		return copyErr
	}
	if closeErr != nil {
		return closeErr
	}
	return os.Chmod(outPath, 0o755)
}

func resolveBuildPaths(options *BuildOptions) error {
	paths := []*string{
		&options.SourceManifestPath,
		&options.OverlayManifestPath,
		&options.TarballsDir,
		&options.NpmManifestPath,
		&options.AssemblerPath,
		&options.BunPath,
		&options.OutPath,
	}
	for _, value := range paths {
		resolved, err := filepath.Abs(*value)
		if err != nil {
			return err
		}
		*value = resolved
	}
	return nil
}

func Build(options BuildOptions) error {
	if err := validateBuildOptions(options); err != nil {
		return err
	}
	if err := resolveBuildPaths(&options); err != nil {
		return err
	}
	if value, ok := os.LookupEnv("BUN_COMPILE_RELEASE"); ok && value != "" {
		return fmt.Errorf("offline OpenCode build refuses BUN_COMPILE_RELEASE=%q", value)
	}
	runner := options.Run
	if runner == nil {
		runner = defaultRunner
	}
	tmpRoot := os.Getenv("TMPDIR")
	if tmpRoot == "" {
		return errors.New("TMPDIR must be set to an isolated scratch directory")
	}
	workRoot, err := os.MkdirTemp(tmpRoot, "opencode-build-")
	if err != nil {
		return fmt.Errorf("create scratch directory: %w", err)
	}
	defer os.RemoveAll(workRoot)

	sourceDir := filepath.Join(workRoot, "source")
	stagedDir := filepath.Join(workRoot, "staged")
	homeDir := filepath.Join(workRoot, "home")
	workTmp := filepath.Join(workRoot, "tmp")
	bunCacheDir := filepath.Join(workRoot, "bun-cache")
	distDir := filepath.Join(workRoot, "dist")
	for _, dir := range []string{sourceDir, stagedDir, homeDir, workTmp, bunCacheDir, distDir} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return fmt.Errorf("create scratch directory %s: %w", dir, err)
		}
	}

	if err := copySourceFromManifest(options.SourceManifestPath, sourceDir); err != nil {
		return err
	}
	if err := verifySourcePackage(sourceDir, options.ExpectVersion); err != nil {
		return err
	}
	if err := verifyOverlayInstalled(sourceDir, options.OverlayManifestPath); err != nil {
		return err
	}

	assemblerEnv := []string{
		"HOME=" + homeDir,
		"PATH=/nonexistent",
		"TMPDIR=" + workTmp,
		"NO_COLOR=1",
	}
	output, err := runner(Command{
		Path: options.AssemblerPath,
		Args: []string{
			"--source", sourceDir,
			"--tarballs", options.TarballsDir,
			"--manifest", options.NpmManifestPath,
			"--out", stagedDir,
		},
		Dir: workRoot,
		Env: assemblerEnv,
	})
	if err != nil {
		return commandError("assemble offline node_modules", err, output)
	}
	if err := verifySourcePackage(stagedDir, options.ExpectVersion); err != nil {
		return err
	}
	if err := verifyOverlayInstalled(stagedDir, options.OverlayManifestPath); err != nil {
		return err
	}
	if err := validateStagedTree(stagedDir); err != nil {
		return err
	}

	bunEnv := []string{
		"HOME=" + homeDir,
		"PATH=/nonexistent",
		"TMPDIR=" + workTmp,
		"NO_COLOR=1",
		"CI=1",
		"BUN_INSTALL_CACHE_DIR=" + bunCacheDir,
		"BUN_DISABLE_TELEMETRY=1",
		"DO_NOT_TRACK=1",
		"OPENCODE_TARGET=" + options.Target,
		"OPENCODE_VERSION=" + options.ExpectVersion,
		"OPENCODE_CHANNEL=latest",
		"HTTP_PROXY=http://127.0.0.1:9",
		"HTTPS_PROXY=http://127.0.0.1:9",
		"ALL_PROXY=http://127.0.0.1:9",
		"NO_PROXY=",
	}
	output, err = runner(Command{
		Path: options.BunPath,
		Args: []string{
			"run",
			"script/build.ts",
			"--single",
			"--skip-install",
			"--skip-web-ui",
			"--skip-ripgrep",
			"--outdir=" + distDir,
		},
		Dir: filepath.Join(stagedDir, "packages", "cli"),
		Env: bunEnv,
	})
	if err != nil {
		return commandError("bun source build", err, output)
	}

	return publishBinary(distDir, options.OutPath, options.ExpectVersion)
}
