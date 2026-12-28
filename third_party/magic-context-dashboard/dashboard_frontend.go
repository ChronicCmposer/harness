package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"crypto/sha512"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

const (
	SchemaVersion              = 1
	InstallScriptPolicy        = "never_run"
	InstallScriptDisposition   = "not_run"
	PackageModeFull            = "full"
	registryURLPrefix          = "https://registry.npmjs.org/"
	tarballFilenamePrefixWidth = 6
)

var (
	packageNamePattern    = regexp.MustCompile(`^(@[a-z0-9][a-z0-9._~-]*/)?[a-z0-9][a-z0-9._~-]*$`)
	packageVersionPattern = regexp.MustCompile(`^[0-9A-Za-z][0-9A-Za-z._+-]*$`)
	sha256HexPattern      = regexp.MustCompile(`^[0-9a-f]{64}$`)
)

type Target struct {
	OS   string `json:"os"`
	CPU  string `json:"cpu"`
	Libc string `json:"libc"`
}

type SourceInfo struct {
	Name              string `json:"name"`
	Version           string `json:"version"`
	LockfileVersion   int    `json:"lockfile_version"`
	ConfigVersion     int    `json:"config_version"`
	LockSHA256        string `json:"lock_sha256"`
	PackageJSONSHA256 string `json:"package_json_sha256"`
	Target            Target `json:"target"`
}

type PlatformFilter struct {
	OS   []string `json:"os,omitempty"`
	CPU  []string `json:"cpu,omitempty"`
	Libc []string `json:"libc,omitempty"`
}

type Package struct {
	Key              string          `json:"key"`
	Name             string          `json:"name"`
	Version          string          `json:"version"`
	URL              string          `json:"url"`
	Integrity        string          `json:"integrity"`
	Dest             string          `json:"dest"`
	Mode             string          `json:"mode"`
	HasInstallScript bool            `json:"has_install_script"`
	Platform         *PlatformFilter `json:"platform,omitempty"`
}

type InstallScriptPackage struct {
	Key         string `json:"key"`
	Name        string `json:"name"`
	Version     string `json:"version"`
	Dest        string `json:"dest"`
	Disposition string `json:"disposition"`
}

type InstallScripts struct {
	Policy   string                 `json:"policy"`
	Packages []InstallScriptPackage `json:"packages"`
}

type Manifest struct {
	SchemaVersion  int            `json:"schema_version"`
	Source         SourceInfo     `json:"source"`
	Packages       []Package      `json:"packages"`
	InstallScripts InstallScripts `json:"install_scripts"`
}

func LoadManifest(filePath string) (Manifest, error) {
	data, err := os.ReadFile(filePath)
	if err != nil {
		return Manifest{}, fmt.Errorf("read manifest %s: %w", filePath, err)
	}
	return ParseManifest(data)
}

func ParseManifest(data []byte) (Manifest, error) {
	decoder := json.NewDecoder(strings.NewReader(string(data)))
	decoder.DisallowUnknownFields()
	var manifest Manifest
	if err := decoder.Decode(&manifest); err != nil {
		return Manifest{}, fmt.Errorf("decode manifest: %w", err)
	}
	var extra interface{}
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return Manifest{}, errors.New("decode manifest: trailing data")
	}
	if err := ValidateManifest(manifest); err != nil {
		return Manifest{}, err
	}
	return manifest, nil
}

func ValidateManifest(manifest Manifest) error {
	violations := []string{}
	add := func(format string, args ...interface{}) {
		violations = append(violations, fmt.Sprintf(format, args...))
	}
	if manifest.SchemaVersion != SchemaVersion {
		add("unsupported schema_version %d", manifest.SchemaVersion)
	}
	if manifest.Source.Name == "" {
		add("source.name must not be empty")
	}
	if manifest.Source.Version == "" {
		add("source.version must not be empty")
	}
	if manifest.Source.LockfileVersion != 1 {
		add("source.lockfile_version must be 1")
	}
	if manifest.Source.ConfigVersion != 1 {
		add("source.config_version must be 1")
	}
	if !sha256HexPattern.MatchString(manifest.Source.LockSHA256) {
		add("source.lock_sha256 must be 64 lowercase hex characters")
	}
	if !sha256HexPattern.MatchString(manifest.Source.PackageJSONSHA256) {
		add("source.package_json_sha256 must be 64 lowercase hex characters")
	}
	if manifest.Source.Target.OS == "" || manifest.Source.Target.CPU == "" || manifest.Source.Target.Libc == "" {
		add("source.target must name os, cpu, and libc")
	}
	if len(manifest.Packages) == 0 {
		add("packages must not be empty")
	}
	if manifest.InstallScripts.Policy != InstallScriptPolicy {
		add("unsupported install_scripts policy %q", manifest.InstallScripts.Policy)
	}
	if manifest.InstallScripts.Packages == nil {
		add("install_scripts.packages must be a list")
	}

	scriptPackages := map[string]InstallScriptPackage{}
	for _, entry := range manifest.InstallScripts.Packages {
		if entry.Key == "" {
			add("install_scripts.packages entries must name a key")
		}
		if _, exists := scriptPackages[entry.Key]; exists {
			add("install_scripts.packages: duplicate key %q", entry.Key)
		}
		if entry.Disposition != InstallScriptDisposition {
			add("install_scripts.packages %q: unsupported disposition %q", entry.Key, entry.Disposition)
		}
		if cleaned, err := CleanRelativePath(entry.Dest); err != nil {
			add("install_scripts.packages %q: dest: %v", entry.Key, err)
		} else if cleaned != entry.Dest {
			add("install_scripts.packages %q: dest %q must be normalized", entry.Key, entry.Dest)
		}
		scriptPackages[entry.Key] = entry
	}

	seenKeys := map[string]bool{}
	seenDests := map[string]string{}
	packageByKey := map[string]Package{}
	previousKey := ""
	for index, pkg := range manifest.Packages {
		if index > 0 && pkg.Key <= previousKey {
			add("packages: key %q is not strictly sorted", pkg.Key)
		}
		previousKey = pkg.Key
		if seenKeys[pkg.Key] {
			add("packages: duplicate key %q", pkg.Key)
		}
		seenKeys[pkg.Key] = true
		packageByKey[pkg.Key] = pkg
		segments, err := ParseKeySegments(pkg.Key)
		if err != nil {
			add("packages: %v", err)
		}
		if !packageNamePattern.MatchString(pkg.Name) {
			add("package %q: invalid name %q", pkg.Key, pkg.Name)
		}
		if !packageVersionPattern.MatchString(pkg.Version) {
			add("package %q: invalid version %q", pkg.Key, pkg.Version)
		}
		expectedURL, urlErr := RegistryTarballURL(pkg.Name, pkg.Version)
		if urlErr != nil {
			add("package %q: %v", pkg.Key, urlErr)
		} else if pkg.URL != expectedURL {
			add("package %q: url %q does not match pinned registry URL %q", pkg.Key, pkg.URL, expectedURL)
		}
		if err := ValidateIntegrity(pkg.Integrity); err != nil {
			add("package %q: %v", pkg.Key, err)
		}
		cleanedDest, destErr := CleanRelativePath(pkg.Dest)
		if destErr != nil {
			add("package %q destination: %v", pkg.Key, destErr)
		} else {
			if cleanedDest != pkg.Dest {
				add("package %q destination %q must be normalized", pkg.Key, pkg.Dest)
			}
			if !strings.HasPrefix(cleanedDest, "node_modules/") && !strings.Contains(cleanedDest, "/node_modules/") {
				add("package %q destination %q must include node_modules", pkg.Key, cleanedDest)
			}
			if len(segments) > 0 && !strings.HasSuffix(cleanedDest, "/"+segments[len(segments)-1]) {
				add("package %q destination %q must end with %q", pkg.Key, cleanedDest, segments[len(segments)-1])
			}
			if existing, duplicate := seenDests[cleanedDest]; duplicate {
				add("packages: duplicate destination %q for %q and %q", cleanedDest, existing, pkg.Key)
			} else {
				seenDests[cleanedDest] = pkg.Key
			}
		}
		if pkg.Mode != PackageModeFull {
			add("package %q: unsupported extraction mode %q", pkg.Key, pkg.Mode)
		}
		if pkg.HasInstallScript {
			entry, ok := scriptPackages[pkg.Key]
			if !ok {
				add("package %q: has_install_script is missing from install_scripts.packages", pkg.Key)
			} else if entry.Name != pkg.Name || entry.Version != pkg.Version || entry.Dest != pkg.Dest {
				add("package %q: install_scripts entry does not match package", pkg.Key)
			}
		}
		if pkg.Platform != nil {
			validatePlatformFilter(pkg.Key, pkg.Platform, manifest.Source.Target, add)
		}
	}
	for _, entry := range manifest.InstallScripts.Packages {
		pkg, ok := packageByKey[entry.Key]
		if !ok {
			add("install_scripts.packages %q: package is missing", entry.Key)
			continue
		}
		if !pkg.HasInstallScript {
			add("install_scripts.packages %q: package is not marked has_install_script", entry.Key)
		}
		if entry.Name != pkg.Name || entry.Version != pkg.Version || entry.Dest != pkg.Dest {
			add("install_scripts.packages %q: name/version/dest does not match package", entry.Key)
		}
	}
	if len(violations) > 0 {
		return errors.New(strings.Join(violations, "\n"))
	}
	return nil
}

func validatePlatformFilter(key string, platform *PlatformFilter, target Target, add func(string, ...interface{})) {
	fields := []struct {
		name   string
		values []string
		target string
	}{
		{"os", platform.OS, target.OS},
		{"cpu", platform.CPU, target.CPU},
		{"libc", platform.Libc, target.Libc},
	}
	for _, field := range fields {
		for _, value := range field.values {
			if value == "" || strings.ContainsAny(value, "/\\") {
				add("package %q: invalid platform.%s value %q", key, field.name, value)
			}
		}
		if target.OS != "" && target.CPU != "" && target.Libc != "" && !MatchesConstraint(field.values, field.target) {
			add("package %q: platform.%s %v is incompatible with target %s", key, field.name, field.values, field.target)
		}
	}
}

func CleanRelativePath(raw string) (string, error) {
	if raw == "" {
		return "", errors.New("path must not be empty")
	}
	if strings.ContainsRune(raw, '\x00') || strings.Contains(raw, "\\") || strings.HasPrefix(raw, "/") {
		return "", fmt.Errorf("path %q must be a relative POSIX path", raw)
	}
	cleaned := path.Clean(raw)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("path %q must not contain '..'", raw)
	}
	if cleaned != raw {
		return "", fmt.Errorf("path %q is not normalized", raw)
	}
	return cleaned, nil
}

func ParseKeySegments(key string) ([]string, error) {
	if key == "" || strings.Contains(key, "\\") || strings.HasPrefix(key, "/") {
		return nil, fmt.Errorf("invalid package key %q", key)
	}
	parts := strings.Split(key, "/")
	segments := make([]string, 0, len(parts))
	for i := 0; i < len(parts); {
		part := parts[i]
		if part == "" {
			return nil, fmt.Errorf("invalid package key %q: empty segment", key)
		}
		if strings.HasPrefix(part, "@") {
			if i+1 >= len(parts) {
				return nil, fmt.Errorf("invalid package key %q: incomplete scoped name", key)
			}
			name := part + "/" + parts[i+1]
			if !packageNamePattern.MatchString(name) {
				return nil, fmt.Errorf("invalid package key %q: bad scoped name %q", key, name)
			}
			segments = append(segments, name)
			i += 2
			continue
		}
		if !packageNamePattern.MatchString(part) {
			return nil, fmt.Errorf("invalid package key %q: bad name %q", key, part)
		}
		segments = append(segments, part)
		i++
	}
	return segments, nil
}

func RegistryTarballURL(name, version string) (string, error) {
	if !packageNamePattern.MatchString(name) {
		return "", fmt.Errorf("invalid package name %q", name)
	}
	if !packageVersionPattern.MatchString(version) {
		return "", fmt.Errorf("invalid package version %q", version)
	}
	base := name
	if strings.HasPrefix(name, "@") {
		_, unscoped, _ := strings.Cut(name, "/")
		base = unscoped
	}
	return registryURLPrefix + name + "/-/" + base + "-" + version + ".tgz", nil
}

func ValidateIntegrity(value string) error {
	if value == "" {
		return errors.New("missing integrity")
	}
	algorithm, encoded, ok := strings.Cut(value, "-")
	if !ok || encoded == "" {
		return fmt.Errorf("malformed integrity %q", value)
	}
	expected := 0
	switch algorithm {
	case "sha512":
		expected = 64
	case "sha256":
		expected = 32
	default:
		return fmt.Errorf("unsupported integrity algorithm %q", algorithm)
	}
	decoded, err := base64.StdEncoding.DecodeString(encoded)
	if err != nil {
		return fmt.Errorf("malformed integrity %q: %w", value, err)
	}
	if len(decoded) != expected {
		return fmt.Errorf("integrity %q has wrong digest length", value)
	}
	return nil
}

func VerifyFileIntegrity(filePath, integrity string) error {
	if err := ValidateIntegrity(integrity); err != nil {
		return err
	}
	algorithm, encoded, _ := strings.Cut(integrity, "-")
	file, err := os.Open(filePath)
	if err != nil {
		return err
	}
	defer file.Close()
	var digest []byte
	switch algorithm {
	case "sha512":
		hasher := sha512.New()
		if _, err := io.Copy(hasher, file); err != nil {
			return err
		}
		digest = hasher.Sum(nil)
	case "sha256":
		hasher := sha256.New()
		if _, err := io.Copy(hasher, file); err != nil {
			return err
		}
		digest = hasher.Sum(nil)
	}
	actual := base64.StdEncoding.EncodeToString(digest)
	if actual != encoded {
		return fmt.Errorf("integrity mismatch for %s: expected %s-%s, got %s-%s", filePath, algorithm, encoded, algorithm, actual)
	}
	return nil
}

func Sha256Hex(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func TarballFilename(index int) string {
	return fmt.Sprintf("%0*d.tgz", tarballFilenamePrefixWidth, index)
}

func MatchesConstraint(values []string, target string) bool {
	if len(values) == 0 {
		return true
	}
	hasPositive := false
	matched := false
	for _, value := range values {
		if strings.HasPrefix(value, "!") {
			if value[1:] == target {
				return false
			}
			continue
		}
		hasPositive = true
		if value == target {
			matched = true
		}
	}
	return !hasPositive || matched
}

func NameLibcCompatible(name, libc string) bool {
	if libc == "glibc" && strings.HasSuffix(name, "-musl") {
		return false
	}
	if libc == "musl" && (strings.HasSuffix(name, "-glibc") || strings.HasSuffix(name, "-gnu")) {
		return false
	}
	return true
}

func assemble(tarballsDir, outDir string, manifest Manifest) error {
	if err := os.MkdirAll(outDir, 0o770); err != nil {
		return fmt.Errorf("create output directory %s: %w", outDir, err)
	}
	seenDestinations := map[string]bool{}
	for index, pkg := range manifest.Packages {
		tarballPath := filepath.Join(tarballsDir, TarballFilename(index))
		if err := VerifyFileIntegrity(tarballPath, pkg.Integrity); err != nil {
			return fmt.Errorf("package %q: %w", pkg.Key, err)
		}
		destination := filepath.Join(outDir, filepath.FromSlash(pkg.Dest))
		if seenDestinations[pkg.Dest] {
			return fmt.Errorf("duplicate package destination %q", pkg.Dest)
		}
		seenDestinations[pkg.Dest] = true
		if err := extractPackage(tarballPath, destination, pkg.Key); err != nil {
			return fmt.Errorf("package %q: %w", pkg.Key, err)
		}
	}
	return validateStagedTree(outDir)
}

func extractPackage(tarballPath, destination, key string) error {
	file, err := os.Open(tarballPath)
	if err != nil {
		return fmt.Errorf("open tarball: %w", err)
	}
	defer file.Close()
	decoder, err := gzip.NewReader(file)
	if err != nil {
		return fmt.Errorf("read gzip tarball: %w", err)
	}
	defer decoder.Close()
	reader := tar.NewReader(decoder)
	seenFiles := map[string]bool{}
	seenDirs := map[string]bool{}
	fileCount := 0
	rootName := ""
	rootNameSet := false
	for {
		header, err := reader.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return fmt.Errorf("read tarball: %w", err)
		}
		switch header.Typeflag {
		case tar.TypeReg, tar.TypeDir:
			root, cleaned, err := splitTarballEntry(header.Name)
			if err != nil {
				return err
			}
			if !rootNameSet {
				rootName = root
				rootNameSet = true
			} else if root != rootName {
				return fmt.Errorf("tarball entry %q has inconsistent top-level directory", header.Name)
			}
			if cleaned == "" {
				if header.Typeflag == tar.TypeReg {
					return fmt.Errorf("tarball entry %q is a file at the archive root", header.Name)
				}
				continue
			}
			if header.Typeflag == tar.TypeReg {
				if seenDirs[cleaned] {
					return fmt.Errorf("tarball entry %q is both file and directory", header.Name)
				}
				if err := writeStagedFile(filepath.Join(destination, filepath.FromSlash(cleaned)), reader, header.FileInfo().Mode().Perm()&0o111 != 0); err != nil {
					return fmt.Errorf("write %s: %w", header.Name, err)
				}
				seenFiles[cleaned] = true
				fileCount++
				continue
			}
			if seenFiles[cleaned] {
				return fmt.Errorf("tarball entry %q is both file and directory", header.Name)
			}
			if !seenDirs[cleaned] {
				if err := os.MkdirAll(filepath.Join(destination, filepath.FromSlash(cleaned)), 0o770); err != nil {
					return fmt.Errorf("create directory %s: %w", header.Name, err)
				}
				seenDirs[cleaned] = true
			}
		case tar.TypeXGlobalHeader:
			continue
		default:
			return fmt.Errorf("unsupported tarball entry %q with type %d", header.Name, header.Typeflag)
		}
	}
	if fileCount == 0 {
		return fmt.Errorf("tarball %s has no files", key)
	}
	return nil
}

func splitTarballEntry(raw string) (string, string, error) {
	if raw == "" || strings.Contains(raw, "\\") || strings.HasPrefix(raw, "/") {
		return "", "", fmt.Errorf("unsafe tarball entry %q", raw)
	}
	cleaned := path.Clean(raw)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", "", fmt.Errorf("unsafe tarball entry %q", raw)
	}
	root, rest, _ := strings.Cut(cleaned, "/")
	if root == "" || strings.Contains(root, "\\") {
		return "", "", fmt.Errorf("unsafe tarball entry %q", raw)
	}
	if rest == "" {
		return root, "", nil
	}
	if _, err := CleanRelativePath(rest); err != nil {
		return "", "", fmt.Errorf("tarball entry %q: %w", raw, err)
	}
	return root, rest, nil
}

func writeStagedFile(destination string, source io.Reader, executable bool) error {
	if err := os.MkdirAll(filepath.Dir(destination), 0o770); err != nil {
		return err
	}
	if info, err := os.Lstat(destination); err == nil {
		if info.IsDir() {
			return fmt.Errorf("destination %s is a directory", destination)
		}
	} else if !errors.Is(err, os.ErrNotExist) {
		return err
	}
	mode := os.FileMode(0o660)
	if executable {
		mode = 0o770
	}
	file, err := os.OpenFile(destination, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, mode)
	if err != nil {
		return err
	}
	defer file.Close()
	if _, err := io.Copy(file, source); err != nil {
		return err
	}
	return file.Chmod(mode)
}

func validateStagedTree(outDir string) error {
	required := []string{
		"packages/dashboard/package.json",
		"packages/dashboard/vite.config.ts",
		"packages/dashboard/scripts/generate-config-manifests.ts",
		"packages/plugin/src/shared/prompt-surface-runtime.ts",
		"packages/plugin/src/tools/light-descriptions.ts",
		"packages/pi-plugin/node_modules/pi-ai-086/dist/models.generated.js",
		"packages/pi-plugin/node_modules/pi-ai-086/dist/models.js",
		"node_modules/vite/bin/vite.js",
		"node_modules/vite/package.json",
		"node_modules/vite-plugin-solid/package.json",
		"node_modules/solid-js/package.json",
		"node_modules/typescript/package.json",
		"node_modules/@biomejs/biome/package.json",
		"node_modules/@biomejs/cli-linux-arm64/package.json",
		"node_modules/@esbuild/linux-arm64/bin/esbuild",
		"node_modules/@rollup/rollup-linux-arm64-gnu/package.json",
		"node_modules/@tauri-apps/cli/package.json",
		"node_modules/@tauri-apps/cli-linux-arm64-gnu/package.json",
	}
	for _, rel := range required {
		info, err := os.Stat(filepath.Join(outDir, filepath.FromSlash(rel)))
		if err != nil {
			return fmt.Errorf("staged tree is missing %s: %w", rel, err)
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("staged tree entry %s is not a regular file", rel)
		}
	}
	return nil
}

type buildOptions struct {
	SourceManifest string
	TarballsDir    string
	NpmManifest    string
	Bun            string
	OutDist        string
	OutAssets      string
}

type sourceEntry struct {
	Relative string
	Path     string
}

type packageJSON struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

func buildFrontend(options buildOptions, stdout, stderr io.Writer) error {
	tmpRoot := os.Getenv("TMPDIR")
	if tmpRoot == "" {
		return errors.New("TMPDIR must be set to an isolated scratch directory")
	}
	absolute := func(field, value string) (string, error) {
		resolved, err := filepath.Abs(value)
		if err != nil {
			return "", fmt.Errorf("resolve %s %s: %w", field, value, err)
		}
		return resolved, nil
	}
	var err error
	if options.SourceManifest, err = absolute("source manifest", options.SourceManifest); err != nil {
		return err
	}
	if options.TarballsDir, err = absolute("tarballs", options.TarballsDir); err != nil {
		return err
	}
	if options.NpmManifest, err = absolute("npm manifest", options.NpmManifest); err != nil {
		return err
	}
	if options.Bun, err = absolute("bun", options.Bun); err != nil {
		return err
	}
	if options.OutDist, err = absolute("out-dist", options.OutDist); err != nil {
		return err
	}
	if options.OutAssets, err = absolute("out-assets", options.OutAssets); err != nil {
		return err
	}

	manifest, err := LoadManifest(options.NpmManifest)
	if err != nil {
		return err
	}
	entries, err := readSourceManifest(options.SourceManifest)
	if err != nil {
		return err
	}

	scratch, err := os.MkdirTemp(tmpRoot, "dashboard-frontend-")
	if err != nil {
		return fmt.Errorf("create scratch directory: %w", err)
	}
	defer os.RemoveAll(scratch)
	rootDir := filepath.Join(scratch, "root")
	homeDir := filepath.Join(scratch, "home")
	tmpDir := filepath.Join(scratch, "tmp")
	cacheDir := filepath.Join(scratch, "cache")
	for _, dir := range []string{rootDir, homeDir, tmpDir, cacheDir, options.OutDist, filepath.Dir(options.OutAssets)} {
		if err := os.MkdirAll(dir, 0o770); err != nil {
			return fmt.Errorf("create directory %s: %w", dir, err)
		}
	}
	if err := copySources(entries, rootDir); err != nil {
		return err
	}
	if err := verifySourceWorkspace(rootDir, manifest); err != nil {
		return err
	}

	env := sanitizedEnv(homeDir, tmpDir, cacheDir)
	if err := assemble(options.TarballsDir, rootDir, manifest); err != nil {
		return fmt.Errorf("assemble node_modules: %w", err)
	}

	dashboardDir := filepath.Join(rootDir, "packages", "dashboard")
	generateOutput, err := runCommand(options.Bun, []string{"scripts/generate-config-manifests.ts"}, dashboardDir, env)
	if err != nil {
		return fmt.Errorf("generate dashboard config manifests: %w\n%s", err, generateOutput)
	}
	if stdout != nil {
		if _, err := io.WriteString(stdout, generateOutput); err != nil {
			return err
		}
	}

	viteEntry := filepath.Join(rootDir, "node_modules", "vite", "bin", "vite.js")
	viteOutput, err := runCommand(options.Bun, []string{viteEntry, "build", "--outDir", options.OutDist, "--emptyOutDir"}, dashboardDir, env)
	if err != nil {
		return fmt.Errorf("build dashboard frontend with Vite: %w\n%s", err, viteOutput)
	}
	if stderr != nil {
		if _, err := io.WriteString(stderr, viteOutput); err != nil {
			return err
		}
	}

	if err := validateDist(options.OutDist); err != nil {
		return err
	}
	if err := writeRustAssetModule(options.OutDist, options.OutAssets); err != nil {
		return err
	}
	return nil
}

func readSourceManifest(manifestPath string) ([]sourceEntry, error) {
	data, err := os.ReadFile(manifestPath)
	if err != nil {
		return nil, fmt.Errorf("read source manifest %s: %w", manifestPath, err)
	}
	lines := strings.Split(strings.TrimSuffix(string(data), "\n"), "\n")
	entries := []sourceEntry{}
	seen := map[string]bool{}
	for _, line := range lines {
		if line == "" {
			continue
		}
		relative, path, ok := strings.Cut(line, "\t")
		if !ok || relative == "" || path == "" {
			return nil, fmt.Errorf("source manifest %s has a malformed entry %q", manifestPath, line)
		}
		cleaned, err := CleanRelativePath(relative)
		if err != nil {
			return nil, fmt.Errorf("source manifest %s: %w", manifestPath, err)
		}
		if cleaned != relative {
			return nil, fmt.Errorf("source manifest %s entry %q is not normalized", manifestPath, relative)
		}
		if seen[relative] {
			return nil, fmt.Errorf("source manifest %s has duplicate entry %q", manifestPath, relative)
		}
		seen[relative] = true
		entries = append(entries, sourceEntry{Relative: relative, Path: path})
	}
	if len(entries) == 0 {
		return nil, fmt.Errorf("source manifest %s is empty", manifestPath)
	}
	return entries, nil
}

func copySources(entries []sourceEntry, rootDir string) error {
	for _, entry := range entries {
		data, err := os.ReadFile(entry.Path)
		if err != nil {
			return fmt.Errorf("read source input %s: %w", entry.Path, err)
		}
		info, err := os.Stat(entry.Path)
		if err != nil {
			return fmt.Errorf("stat source input %s: %w", entry.Path, err)
		}
		destination := filepath.Join(rootDir, filepath.FromSlash(entry.Relative))
		if err := os.MkdirAll(filepath.Dir(destination), 0o770); err != nil {
			return fmt.Errorf("create source directory for %s: %w", entry.Relative, err)
		}
		mode := os.FileMode(0o660)
		if info.Mode().Perm()&0o111 != 0 {
			mode = 0o770
		}
		if err := os.WriteFile(destination, data, mode); err != nil {
			return fmt.Errorf("write source input %s: %w", entry.Relative, err)
		}
	}
	return nil
}

func verifySourceWorkspace(rootDir string, manifest Manifest) error {
	packagePath := filepath.Join(rootDir, "packages", "dashboard", "package.json")
	data, err := os.ReadFile(packagePath)
	if err != nil {
		return fmt.Errorf("read dashboard package.json: %w", err)
	}
	var pkg packageJSON
	if err := json.Unmarshal(data, &pkg); err != nil {
		return fmt.Errorf("parse dashboard package.json: %w", err)
	}
	if pkg.Name != manifest.Source.Name || pkg.Version != manifest.Source.Version {
		return fmt.Errorf("dashboard package.json %s@%s does not match npm.lock.json source %s@%s", pkg.Name, pkg.Version, manifest.Source.Name, manifest.Source.Version)
	}
	if actual := Sha256Hex(data); actual != manifest.Source.PackageJSONSHA256 {
		return fmt.Errorf("dashboard package.json sha256 %s does not match npm.lock.json source %s", actual, manifest.Source.PackageJSONSHA256)
	}
	lockData, err := os.ReadFile(filepath.Join(rootDir, "bun.lock"))
	if err != nil {
		return fmt.Errorf("read staged bun.lock: %w", err)
	}
	if actual := Sha256Hex(lockData); actual != manifest.Source.LockSHA256 {
		return fmt.Errorf("staged bun.lock sha256 %s does not match npm.lock.json source %s", actual, manifest.Source.LockSHA256)
	}
	required := []string{
		"packages/dashboard/vite.config.ts",
		"packages/dashboard/index.html",
		"packages/dashboard/scripts/generate-config-manifests.ts",
		"packages/dashboard/scripts/config-manifests.ts",
		"packages/dashboard/public/assets/theme-boot.js",
	}
	for _, rel := range required {
		info, err := os.Stat(filepath.Join(rootDir, filepath.FromSlash(rel)))
		if err != nil {
			return fmt.Errorf("source staging is missing %s: %w", rel, err)
		}
		if !info.Mode().IsRegular() {
			return fmt.Errorf("source staging entry %s is not a regular file", rel)
		}
	}
	return nil
}

func sanitizedEnv(homeDir, tmpDir, cacheDir string) []string {
	return []string{
		"HOME=" + homeDir,
		"TMPDIR=" + tmpDir,
		"PATH=/nonexistent",
		"NO_COLOR=1",
		"CI=1",
		"BUN_INSTALL_CACHE_DIR=" + cacheDir,
		"BUN_DISABLE_TELEMETRY=1",
		"DO_NOT_TRACK=1",
		"HTTP_PROXY=http://127.0.0.1:1",
		"HTTPS_PROXY=http://127.0.0.1:1",
		"ALL_PROXY=http://127.0.0.1:1",
		"http_proxy=http://127.0.0.1:1",
		"https_proxy=http://127.0.0.1:1",
		"all_proxy=http://127.0.0.1:1",
	}
}

func runCommand(executable string, args []string, dir string, env []string) (string, error) {
	command := exec.Command(executable, args...)
	command.Dir = dir
	command.Env = env
	var output bytes.Buffer
	command.Stdout = &output
	command.Stderr = &output
	err := command.Run()
	return output.String(), err
}

func validateDist(distDir string) error {
	entries := []string{}
	if err := filepath.WalkDir(distDir, func(path string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if path == distDir {
			return nil
		}
		relative, err := filepath.Rel(distDir, path)
		if err != nil {
			return err
		}
		relative = filepath.ToSlash(relative)
		if entry.Type()&os.ModeSymlink != 0 {
			return fmt.Errorf("dist entry %s is a symlink", relative)
		}
		if entry.IsDir() {
			return nil
		}
		info, err := entry.Info()
		if err != nil {
			return err
		}
		if !info.Mode().IsRegular() || info.Size() == 0 {
			return fmt.Errorf("dist entry %s must be a non-empty regular file", relative)
		}
		if !isSafeAssetPath(relative) {
			return fmt.Errorf("dist entry %s has an unsupported character", relative)
		}
		entries = append(entries, relative)
		return nil
	}); err != nil {
		return err
	}
	if len(entries) == 0 {
		return errors.New("dist output is empty")
	}
	sort.Strings(entries)
	hasIndex := false
	for _, entry := range entries {
		if entry == "index.html" {
			hasIndex = true
		}
	}
	if !hasIndex {
		return errors.New("dist output is missing index.html")
	}
	return nil
}

func isSafeAssetPath(relative string) bool {
	if relative == "" || strings.HasPrefix(relative, "/") || strings.Contains(relative, "\\") {
		return false
	}
	for _, part := range strings.Split(relative, "/") {
		if part == "" || part == "." || part == ".." {
			return false
		}
	}
	for _, b := range []byte(relative) {
		if b < 0x21 || b > 0x7e || b == '"' || b == '\\' {
			return false
		}
	}
	return true
}

func contentTypeForPath(relative string) string {
	extension := filepath.Ext(relative)
	switch extension {
	case ".html":
		return "text/html; charset=utf-8"
	case ".js", ".mjs":
		return "text/javascript; charset=utf-8"
	case ".css":
		return "text/css; charset=utf-8"
	case ".json":
		return "application/json; charset=utf-8"
	case ".svg":
		return "image/svg+xml"
	case ".png":
		return "image/png"
	case ".jpg", ".jpeg":
		return "image/jpeg"
	case ".gif":
		return "image/gif"
	case ".webp":
		return "image/webp"
	case ".ico":
		return "image/x-icon"
	case ".wasm":
		return "application/wasm"
	case ".txt":
		return "text/plain; charset=utf-8"
	default:
		return "application/octet-stream"
	}
}

func writeRustAssetModule(distDir, assetsPath string) error {
	files := []string{}
	if err := filepath.WalkDir(distDir, func(path string, entry fs.DirEntry, walkErr error) error {
		if walkErr != nil {
			return walkErr
		}
		if entry.IsDir() {
			return nil
		}
		relative, err := filepath.Rel(distDir, path)
		if err != nil {
			return err
		}
		relative = filepath.ToSlash(relative)
		if !isSafeAssetPath(relative) {
			return fmt.Errorf("dist entry %s has an unsupported character", relative)
		}
		files = append(files, relative)
		return nil
	}); err != nil {
		return err
	}
	sort.Strings(files)
	assetsDir := filepath.Dir(assetsPath)
	var builder strings.Builder
	builder.WriteString("pub struct Asset {\n")
	builder.WriteString("    pub data: &'static [u8],\n")
	builder.WriteString("    pub content_type: &'static str,\n")
	builder.WriteString("}\n\n")
	builder.WriteString("pub fn get(path: &str) -> Option<Asset> {\n")
	builder.WriteString("    match path {\n")
	for _, relative := range files {
		absFile := filepath.Join(distDir, filepath.FromSlash(relative))
		includePath, err := filepath.Rel(assetsDir, absFile)
		if err != nil {
			return err
		}
		includePath = filepath.ToSlash(includePath)
		fmt.Fprintf(&builder, "        %q => Some(Asset {\n", relative)
		fmt.Fprintf(&builder, "            data: include_bytes!(%q),\n", includePath)
		fmt.Fprintf(&builder, "            content_type: %q,\n", contentTypeForPath(relative))
		builder.WriteString("        }),\n")
	}
	builder.WriteString("        _ => None,\n")
	builder.WriteString("    }\n")
	builder.WriteString("}\n")
	return os.WriteFile(assetsPath, []byte(builder.String()), 0o660)
}

const (
	dashboardWorkspacePath = "packages/dashboard"
	piPluginWorkspacePath  = "packages/pi-plugin"
	piAIKey                = "pi-ai-086"
	piAIDestination        = "packages/pi-plugin/node_modules/pi-ai-086"
)

var buildTarget = Target{OS: "linux", CPU: "arm64", Libc: "glibc"}

type rootManifest struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

type bunWorkspace struct {
	Name                 string            `json:"name"`
	Version              string            `json:"version"`
	Dependencies         map[string]string `json:"dependencies"`
	DevDependencies      map[string]string `json:"devDependencies"`
	OptionalDependencies map[string]string `json:"optionalDependencies"`
}

type bunLock struct {
	LockfileVersion int                        `json:"lockfileVersion"`
	ConfigVersion   int                        `json:"configVersion"`
	Workspaces      map[string]bunWorkspace    `json:"workspaces"`
	Packages        map[string]json.RawMessage `json:"packages"`
}

type bunMeta struct {
	OS                   []string
	CPU                  []string
	Libc                 []string
	HasOS                bool
	HasCPU               bool
	HasLibc              bool
	HasInstallScript     bool
	Dependencies         map[string]string
	OptionalDependencies map[string]string
}

type bunPackage struct {
	Name          string
	Version       string
	Integrity     string
	WorkspacePath string
	Meta          bunMeta
}

type sourceTree interface {
	ReadFile(rel string) ([]byte, error)
}

type dirSource struct {
	root string
}

func (s dirSource) ReadFile(rel string) ([]byte, error) {
	cleaned, err := CleanRelativePath(rel)
	if err != nil {
		return nil, err
	}
	data, err := os.ReadFile(filepath.Join(s.root, filepath.FromSlash(cleaned)))
	if err != nil {
		return nil, fmt.Errorf("read %s: %w", rel, err)
	}
	return data, nil
}

type archiveSource struct {
	files map[string][]byte
}

func (s archiveSource) ReadFile(rel string) ([]byte, error) {
	cleaned, err := CleanRelativePath(rel)
	if err != nil {
		return nil, err
	}
	data, ok := s.files[cleaned]
	if !ok {
		return nil, fmt.Errorf("archive is missing %s", rel)
	}
	return data, nil
}

func openSource(sourcePath string) (sourceTree, error) {
	info, err := os.Stat(sourcePath)
	if err != nil {
		return nil, fmt.Errorf("stat source %s: %w", sourcePath, err)
	}
	if info.IsDir() {
		return dirSource{root: sourcePath}, nil
	}
	return openArchiveSource(sourcePath)
}

func openArchiveSource(archivePath string) (sourceTree, error) {
	file, err := os.Open(archivePath)
	if err != nil {
		return nil, fmt.Errorf("open source archive %s: %w", archivePath, err)
	}
	defer file.Close()
	decoder, err := gzip.NewReader(file)
	if err != nil {
		return nil, fmt.Errorf("read source archive %s: %w", archivePath, err)
	}
	defer decoder.Close()
	reader := tar.NewReader(decoder)
	raw := map[string][]byte{}
	for {
		header, err := reader.Next()
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return nil, fmt.Errorf("read source archive %s: %w", archivePath, err)
		}
		if header.Typeflag == tar.TypeDir {
			continue
		}
		if header.Typeflag != tar.TypeReg {
			return nil, fmt.Errorf("source archive %s contains unsupported entry %q", archivePath, header.Name)
		}
		cleaned, err := cleanArchivePath(header.Name)
		if err != nil {
			return nil, err
		}
		if _, exists := raw[cleaned]; exists {
			return nil, fmt.Errorf("source archive %s contains duplicate entry %q", archivePath, cleaned)
		}
		data, err := io.ReadAll(reader)
		if err != nil {
			return nil, fmt.Errorf("read %s from source archive: %w", header.Name, err)
		}
		raw[cleaned] = data
	}
	if len(raw) == 0 {
		return nil, fmt.Errorf("source archive %s is empty", archivePath)
	}
	prefix := ""
	if _, ok := raw["bun.lock"]; !ok {
		first := ""
		for name := range raw {
			first = name
			break
		}
		segment, _, found := strings.Cut(first, "/")
		if !found || segment == "" {
			return nil, fmt.Errorf("source archive %s has no root bun.lock", archivePath)
		}
		prefix = segment + "/"
		for name := range raw {
			if !strings.HasPrefix(name, prefix) {
				return nil, fmt.Errorf("source archive %s does not share a single top-level directory", archivePath)
			}
		}
	}
	files := map[string][]byte{}
	for name, data := range raw {
		rel := strings.TrimPrefix(name, prefix)
		if _, exists := files[rel]; exists {
			return nil, fmt.Errorf("source archive %s contains duplicate stripped entry %q", archivePath, rel)
		}
		files[rel] = data
	}
	if _, ok := files["bun.lock"]; !ok {
		return nil, fmt.Errorf("source archive %s is missing bun.lock", archivePath)
	}
	return archiveSource{files: files}, nil
}

func cleanArchivePath(raw string) (string, error) {
	if raw == "" || strings.Contains(raw, "\\") || strings.HasPrefix(raw, "/") {
		return "", fmt.Errorf("unsafe archive path %q", raw)
	}
	cleaned := path.Clean(raw)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("unsafe archive path %q", raw)
	}
	return cleaned, nil
}

func stripJSONC(data []byte) ([]byte, error) {
	var out bytes.Buffer
	inString := false
	escaped := false
	for i := 0; i < len(data); i++ {
		c := data[i]
		if inString {
			out.WriteByte(c)
			if escaped {
				escaped = false
			} else if c == '\\' {
				escaped = true
			} else if c == '"' {
				inString = false
			}
			continue
		}
		if c == '"' {
			inString = true
			out.WriteByte(c)
			continue
		}
		if c == '/' && i+1 < len(data) {
			if data[i+1] == '/' {
				i += 2
				for i < len(data) && data[i] != '\n' {
					i++
				}
				if i < len(data) {
					out.WriteByte(data[i])
				}
				continue
			}
			if data[i+1] == '*' {
				i += 2
				for i+1 < len(data) && !(data[i] == '*' && data[i+1] == '/') {
					i++
				}
				if i+1 >= len(data) {
					return nil, errors.New("unterminated comment in bun.lock")
				}
				i++
				continue
			}
		}
		out.WriteByte(c)
	}
	source := out.Bytes()
	var result bytes.Buffer
	inString = false
	escaped = false
	for i := 0; i < len(source); i++ {
		c := source[i]
		if inString {
			result.WriteByte(c)
			if escaped {
				escaped = false
			} else if c == '\\' {
				escaped = true
			} else if c == '"' {
				inString = false
			}
			continue
		}
		if c == '"' {
			inString = true
			result.WriteByte(c)
			continue
		}
		if c == ',' {
			j := i + 1
			for j < len(source) && (source[j] == ' ' || source[j] == '\t' || source[j] == '\r' || source[j] == '\n') {
				j++
			}
			if j < len(source) && (source[j] == '}' || source[j] == ']') {
				continue
			}
		}
		result.WriteByte(c)
	}
	return result.Bytes(), nil
}

func stringListFromJSON(raw interface{}, field, key string) ([]string, error) {
	switch value := raw.(type) {
	case string:
		if value == "" {
			return nil, fmt.Errorf("package %q field %q must not be empty", key, field)
		}
		return []string{value}, nil
	case []interface{}:
		if len(value) == 0 {
			return nil, fmt.Errorf("package %q field %q must not be empty", key, field)
		}
		result := make([]string, 0, len(value))
		for _, item := range value {
			text, ok := item.(string)
			if !ok || text == "" {
				return nil, fmt.Errorf("package %q field %q entries must be non-empty strings", key, field)
			}
			result = append(result, text)
		}
		return result, nil
	default:
		return nil, fmt.Errorf("package %q field %q must be a string or list of strings", key, field)
	}
}

func stringMapFromJSON(raw interface{}, field, key string) (map[string]string, error) {
	if raw == nil {
		return nil, nil
	}
	object, ok := raw.(map[string]interface{})
	if !ok {
		return nil, fmt.Errorf("package %q field %q must be an object", key, field)
	}
	result := make(map[string]string, len(object))
	for name, value := range object {
		text, ok := value.(string)
		if !ok || text == "" {
			return nil, fmt.Errorf("package %q field %q entry %q must be a non-empty string", key, field, name)
		}
		result[name] = text
	}
	return result, nil
}

func parseBunMeta(raw json.RawMessage, key string) (bunMeta, error) {
	if len(raw) == 0 {
		return bunMeta{}, nil
	}
	var object map[string]interface{}
	if err := json.Unmarshal(raw, &object); err != nil {
		return bunMeta{}, fmt.Errorf("package %q metadata: %w", key, err)
	}
	var meta bunMeta
	if value, ok := object["os"]; ok {
		values, err := stringListFromJSON(value, "os", key)
		if err != nil {
			return bunMeta{}, err
		}
		meta.OS = values
		meta.HasOS = true
	}
	if value, ok := object["cpu"]; ok {
		values, err := stringListFromJSON(value, "cpu", key)
		if err != nil {
			return bunMeta{}, err
		}
		meta.CPU = values
		meta.HasCPU = true
	}
	if value, ok := object["libc"]; ok {
		values, err := stringListFromJSON(value, "libc", key)
		if err != nil {
			return bunMeta{}, err
		}
		meta.Libc = values
		meta.HasLibc = true
	}
	if value, ok := object["hasInstallScript"]; ok {
		flag, ok := value.(bool)
		if !ok {
			return bunMeta{}, fmt.Errorf("package %q field %q must be a boolean", key, "hasInstallScript")
		}
		meta.HasInstallScript = flag
	}
	if value, ok := object["dependencies"]; ok {
		deps, err := stringMapFromJSON(value, "dependencies", key)
		if err != nil {
			return bunMeta{}, err
		}
		meta.Dependencies = deps
	}
	if value, ok := object["optionalDependencies"]; ok {
		deps, err := stringMapFromJSON(value, "optionalDependencies", key)
		if err != nil {
			return bunMeta{}, err
		}
		meta.OptionalDependencies = deps
	}
	return meta, nil
}

func splitResolution(resolution string) (string, string, error) {
	index := strings.LastIndex(resolution, "@")
	if index <= 0 || index == len(resolution)-1 {
		return "", "", fmt.Errorf("invalid resolution %q", resolution)
	}
	name := resolution[:index]
	version := resolution[index+1:]
	if _, err := RegistryTarballURL(name, version); err != nil {
		return "", "", fmt.Errorf("invalid resolution %q: %w", resolution, err)
	}
	return name, version, nil
}

func parseBunPackage(key string, raw json.RawMessage) (bunPackage, error) {
	var elements []json.RawMessage
	if err := json.Unmarshal(raw, &elements); err != nil {
		return bunPackage{}, fmt.Errorf("package %q entry: %w", key, err)
	}
	switch len(elements) {
	case 1:
		var resolution string
		if err := json.Unmarshal(elements[0], &resolution); err != nil {
			return bunPackage{}, fmt.Errorf("package %q resolution: %w", key, err)
		}
		const marker = "@workspace:"
		index := strings.LastIndex(resolution, marker)
		if index <= 0 || index+len(marker) >= len(resolution) {
			return bunPackage{}, fmt.Errorf("package %q has unsupported workspace resolution %q", key, resolution)
		}
		workspacePath, err := CleanRelativePath(resolution[index+len(marker):])
		if err != nil {
			return bunPackage{}, fmt.Errorf("package %q workspace path: %w", key, err)
		}
		return bunPackage{WorkspacePath: workspacePath}, nil
	case 4:
		var resolution, registry, integrity string
		if err := json.Unmarshal(elements[0], &resolution); err != nil {
			return bunPackage{}, fmt.Errorf("package %q resolution: %w", key, err)
		}
		if err := json.Unmarshal(elements[1], &registry); err != nil {
			return bunPackage{}, fmt.Errorf("package %q registry: %w", key, err)
		}
		if registry != "" {
			return bunPackage{}, fmt.Errorf("package %q uses unsupported registry field %q", key, registry)
		}
		meta, err := parseBunMeta(elements[2], key)
		if err != nil {
			return bunPackage{}, err
		}
		if err := json.Unmarshal(elements[3], &integrity); err != nil {
			return bunPackage{}, fmt.Errorf("package %q integrity: %w", key, err)
		}
		if err := ValidateIntegrity(integrity); err != nil {
			return bunPackage{}, fmt.Errorf("package %q: %w", key, err)
		}
		name, version, err := splitResolution(resolution)
		if err != nil {
			return bunPackage{}, fmt.Errorf("package %q: %w", key, err)
		}
		if _, err := ParseKeySegments(key); err != nil {
			return bunPackage{}, err
		}
		return bunPackage{
			Name:      name,
			Version:   version,
			Integrity: integrity,
			Meta:      meta,
		}, nil
	default:
		return bunPackage{}, fmt.Errorf("package %q has unsupported bun.lock entry shape with %d elements", key, len(elements))
	}
}

func (p bunPackage) compatible(target Target) bool {
	if p.WorkspacePath != "" {
		return true
	}
	if !NameLibcCompatible(p.Name, target.Libc) {
		return false
	}
	return MatchesConstraint(p.Meta.OS, target.OS) &&
		MatchesConstraint(p.Meta.CPU, target.CPU) &&
		MatchesConstraint(p.Meta.Libc, target.Libc)
}

func compatibleWithAncestors(key string, parsed map[string]bunPackage, target Target) (bool, error) {
	segments, err := ParseKeySegments(key)
	if err != nil {
		return false, err
	}
	for i := 1; i < len(segments); i++ {
		prefix := strings.Join(segments[:i], "/")
		if ancestor, ok := parsed[prefix]; ok && !ancestor.compatible(target) {
			return false, nil
		}
	}
	entry, ok := parsed[key]
	if !ok {
		return false, fmt.Errorf("bun.lock is missing package %q", key)
	}
	return entry.compatible(target), nil
}

func resolveKey(fromKey, dependency string, parsed map[string]bunPackage) (string, bool) {
	if fromKey != "" {
		segments, err := ParseKeySegments(fromKey)
		if err == nil {
			for n := len(segments); n > 0; n-- {
				candidate := strings.Join(segments[:n], "/") + "/" + dependency
				if _, ok := parsed[candidate]; ok {
					return candidate, true
				}
			}
		}
	}
	if _, ok := parsed[dependency]; ok {
		return dependency, true
	}
	return "", false
}

func destinationFor(key string) (string, error) {
	segments, err := ParseKeySegments(key)
	if err != nil {
		return "", err
	}
	base := "node_modules/" + segments[0]
	if segments[0] == piAIKey {
		base = piAIDestination
	}
	for _, segment := range segments[1:] {
		base += "/node_modules/" + segment
	}
	if _, err := CleanRelativePath(base); err != nil {
		return "", fmt.Errorf("package %q destination: %w", key, err)
	}
	return base, nil
}

func GenerateFromPath(sourcePath string) (Manifest, error) {
	source, err := openSource(sourcePath)
	if err != nil {
		return Manifest{}, err
	}
	packageJSONBytes, err := source.ReadFile(dashboardWorkspacePath + "/package.json")
	if err != nil {
		return Manifest{}, err
	}
	var dashboardPackage rootManifest
	if err := json.Unmarshal(packageJSONBytes, &dashboardPackage); err != nil {
		return Manifest{}, fmt.Errorf("parse %s/package.json: %w", dashboardWorkspacePath, err)
	}
	if dashboardPackage.Name == "" || dashboardPackage.Version == "" {
		return Manifest{}, fmt.Errorf("%s/package.json: missing name or version", dashboardWorkspacePath)
	}
	lockBytes, err := source.ReadFile("bun.lock")
	if err != nil {
		return Manifest{}, err
	}
	stripped, err := stripJSONC(lockBytes)
	if err != nil {
		return Manifest{}, err
	}
	var lock bunLock
	if err := json.Unmarshal(stripped, &lock); err != nil {
		return Manifest{}, fmt.Errorf("parse bun.lock: %w", err)
	}
	if lock.LockfileVersion != 1 || lock.ConfigVersion != 1 {
		return Manifest{}, fmt.Errorf("unsupported bun.lock versions: lockfileVersion=%d configVersion=%d", lock.LockfileVersion, lock.ConfigVersion)
	}
	workspace, ok := lock.Workspaces[dashboardWorkspacePath]
	if !ok {
		return Manifest{}, fmt.Errorf("bun.lock: missing %s workspace entry", dashboardWorkspacePath)
	}
	if workspace.Name != dashboardPackage.Name || workspace.Version != dashboardPackage.Version {
		return Manifest{}, fmt.Errorf("bun.lock %s workspace %r@%r does not match package.json %r@%r", dashboardWorkspacePath, workspace.Name, workspace.Version, dashboardPackage.Name, dashboardPackage.Version)
	}
	if _, ok := lock.Workspaces[piPluginWorkspacePath]; !ok {
		return Manifest{}, fmt.Errorf("bun.lock: missing %s workspace entry", piPluginWorkspacePath)
	}

	parsed := make(map[string]bunPackage, len(lock.Packages))
	for key, raw := range lock.Packages {
		entry, err := parseBunPackage(key, raw)
		if err != nil {
			return Manifest{}, err
		}
		parsed[key] = entry
	}

	selected := map[string]bool{}
	queue := []string{}
	enqueue := func(key string) {
		if !selected[key] {
			queue = append(queue, key)
		}
	}
	seedDependencies := []string{}
	for _, dependencies := range []map[string]string{workspace.Dependencies, workspace.DevDependencies, workspace.OptionalDependencies} {
		names := make([]string, 0, len(dependencies))
		for name := range dependencies {
			names = append(names, name)
		}
		sort.Strings(names)
		seedDependencies = append(seedDependencies, names...)
	}
	for _, dependency := range seedDependencies {
		key, ok := resolveKey("", dependency, parsed)
		if !ok {
			return Manifest{}, fmt.Errorf("workspace dependency %q is missing from bun.lock", dependency)
		}
		enqueue(key)
	}
	if _, ok := parsed[piAIKey]; !ok {
		return Manifest{}, fmt.Errorf("bun.lock is missing %q required by generate:config", piAIKey)
	}
	enqueue(piAIKey)

	for len(queue) > 0 {
		key := queue[0]
		queue = queue[1:]
		if selected[key] {
			continue
		}
		compatible, err := compatibleWithAncestors(key, parsed, buildTarget)
		if err != nil {
			return Manifest{}, err
		}
		if !compatible {
			continue
		}
		selected[key] = true
		entry := parsed[key]
		dependencyNames := map[string]bool{}
		for name := range entry.Meta.Dependencies {
			dependencyNames[name] = true
		}
		for name := range entry.Meta.OptionalDependencies {
			dependencyNames[name] = true
		}
		names := make([]string, 0, len(dependencyNames))
		for name := range dependencyNames {
			names = append(names, name)
		}
		sort.Strings(names)
		for _, dependency := range names {
			resolved, ok := resolveKey(key, dependency, parsed)
			if !ok {
				return Manifest{}, fmt.Errorf("package %q dependency %q is missing from bun.lock", key, dependency)
			}
			enqueue(resolved)
		}
	}

	keys := make([]string, 0, len(selected))
	for key := range selected {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	packages := make([]Package, 0, len(keys))
	scriptPackages := make([]InstallScriptPackage, 0)
	for _, key := range keys {
		entry := parsed[key]
		dest, err := destinationFor(key)
		if err != nil {
			return Manifest{}, err
		}
		url, err := RegistryTarballURL(entry.Name, entry.Version)
		if err != nil {
			return Manifest{}, fmt.Errorf("package %q: %w", key, err)
		}
		pkg := Package{
			Key:              key,
			Name:             entry.Name,
			Version:          entry.Version,
			URL:              url,
			Integrity:        entry.Integrity,
			Dest:             dest,
			Mode:             PackageModeFull,
			HasInstallScript: entry.Meta.HasInstallScript,
		}
		if entry.Meta.HasOS || entry.Meta.HasCPU || entry.Meta.HasLibc {
			pkg.Platform = &PlatformFilter{
				OS:   entry.Meta.OS,
				CPU:  entry.Meta.CPU,
				Libc: entry.Meta.Libc,
			}
		}
		if entry.Meta.HasInstallScript {
			scriptPackages = append(scriptPackages, InstallScriptPackage{
				Key:         key,
				Name:        entry.Name,
				Version:     entry.Version,
				Dest:        dest,
				Disposition: InstallScriptDisposition,
			})
		}
		packages = append(packages, pkg)
	}

	generated := Manifest{
		SchemaVersion: SchemaVersion,
		Source: SourceInfo{
			Name:              dashboardPackage.Name,
			Version:           dashboardPackage.Version,
			LockfileVersion:   lock.LockfileVersion,
			ConfigVersion:     lock.ConfigVersion,
			LockSHA256:        Sha256Hex(lockBytes),
			PackageJSONSHA256: Sha256Hex(packageJSONBytes),
			Target:            buildTarget,
		},
		Packages: packages,
		InstallScripts: InstallScripts{
			Policy:   InstallScriptPolicy,
			Packages: scriptPackages,
		},
	}
	if err := ValidateManifest(generated); err != nil {
		return Manifest{}, err
	}
	return generated, nil
}

func ValidateJSON(data []byte) error {
	_, err := ParseManifest(data)
	return err
}

func MarshalManifest(generated Manifest) ([]byte, error) {
	data, err := json.MarshalIndent(generated, "", "  ")
	if err != nil {
		return nil, err
	}
	return append(data, '\n'), nil
}

func main() {
	os.Exit(run(os.Args[1:], os.Stdout, os.Stderr))
}

func run(args []string, stdout, stderr io.Writer) int {
	if len(args) == 0 {
		fmt.Fprintln(stderr, "usage: dashboard_frontend <build|deps> [flags]")
		return 2
	}
	switch args[0] {
	case "build":
		return runBuild(args[1:], stdout, stderr)
	case "deps":
		return runDeps(args[1:], stdout, stderr)
	default:
		fmt.Fprintf(stderr, "unknown command %q\n", args[0])
		return 2
	}
}

func runBuild(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("dashboard_frontend build", flag.ContinueOnError)
	flags.SetOutput(stderr)
	sourceManifest := flags.String("source-manifest", "", "path to the staged source manifest")
	tarballsDir := flags.String("tarballs", "", "directory containing pinned npm tarballs")
	npmManifest := flags.String("npm-manifest", "", "path to npm.lock.json")
	bun := flags.String("bun", "", "path to the pinned Bun binary")
	outDist := flags.String("out-dist", "", "output directory for the Vite dist tree")
	outAssets := flags.String("out-assets", "", "output path for the generated Rust asset module")
	if err := flags.Parse(args); err != nil {
		return 2
	}
	if flags.NArg() != 0 {
		fmt.Fprintf(stderr, "unexpected arguments: %v\n", flags.Args())
		return 2
	}
	if *sourceManifest == "" || *tarballsDir == "" || *npmManifest == "" || *bun == "" || *outDist == "" || *outAssets == "" {
		fmt.Fprintln(stderr, "--source-manifest, --tarballs, --npm-manifest, --bun, --out-dist, and --out-assets are required")
		return 2
	}
	options := buildOptions{
		SourceManifest: *sourceManifest,
		TarballsDir:    *tarballsDir,
		NpmManifest:    *npmManifest,
		Bun:            *bun,
		OutDist:        *outDist,
		OutAssets:      *outAssets,
	}
	if err := buildFrontend(options, stdout, stderr); err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	return 0
}

func runDeps(args []string, stdout, stderr io.Writer) int {
	flags := flag.NewFlagSet("dashboard_frontend deps", flag.ContinueOnError)
	flags.SetOutput(stderr)
	sourcePath := flags.String("source", "", "path to the Magic Context dashboard source directory or tar.gz archive")
	outputPath := flags.String("out", "", "path to write npm.lock.json (defaults to stdout)")
	validatePath := flags.String("validate", "", "validate an existing npm.lock.json without network access")
	if err := flags.Parse(args); err != nil {
		return 2
	}
	if flags.NArg() != 0 {
		fmt.Fprintf(stderr, "unexpected arguments: %v\n", flags.Args())
		return 2
	}
	if *validatePath != "" {
		data, err := os.ReadFile(*validatePath)
		if err != nil {
			fmt.Fprintln(stderr, err)
			return 1
		}
		if err := ValidateJSON(data); err != nil {
			fmt.Fprintln(stderr, err)
			return 1
		}
		return 0
	}
	if *sourcePath == "" {
		fmt.Fprintln(stderr, "--source is required")
		return 2
	}
	generated, err := GenerateFromPath(*sourcePath)
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	output, err := MarshalManifest(generated)
	if err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	if *outputPath == "" {
		if _, err := stdout.Write(output); err != nil {
			fmt.Fprintln(stderr, err)
			return 1
		}
		return 0
	}
	if err := os.WriteFile(*outputPath, output, 0o660); err != nil {
		fmt.Fprintln(stderr, err)
		return 1
	}
	return 0
}
