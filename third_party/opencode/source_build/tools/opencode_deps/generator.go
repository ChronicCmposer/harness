package main

import (
	"archive/tar"
	"bytes"
	"compress/gzip"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
)

const (
	manifestSchemaVersion = 1
	registryPrefix        = "https://registry.npmjs.org/"
	installScriptPolicy   = "never_run"
	installScriptDispose  = "not_run"
	packageModeFull       = "full"
)

var (
	packageNamePattern    = regexp.MustCompile(`^(@[a-z0-9][a-z0-9._~-]*/)?[a-z0-9][a-z0-9._~-]*$`)
	packageVersionPattern = regexp.MustCompile(`^[0-9A-Za-z][0-9A-Za-z._+-]*$`)
	sha256HexPattern      = regexp.MustCompile(`^[0-9a-f]{64}$`)
	buildTarget           = Target{OS: "linux", CPU: "arm64", Libc: "glibc"}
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
	Patch            string          `json:"patch,omitempty"`
	Platform         *PlatformFilter `json:"platform,omitempty"`
}

type Workspace struct {
	Name    string `json:"name"`
	Path    string `json:"path"`
	Link    string `json:"link"`
	Version string `json:"version,omitempty"`
}

type Patch struct {
	Package string `json:"package"`
	Name    string `json:"name"`
	Version string `json:"version"`
	Path    string `json:"path"`
	SHA256  string `json:"sha256"`
}

type InstallScriptPackage struct {
	Key         string `json:"key"`
	Name        string `json:"name"`
	Version     string `json:"version"`
	Dest        string `json:"dest"`
	Disposition string `json:"disposition"`
}

type InstallScripts struct {
	Policy                     string                 `json:"policy"`
	TrustedDependencies        []string               `json:"trusted_dependencies"`
	DeclaredTrustedDependencies []string              `json:"declared_trusted_dependencies"`
	Packages                   []InstallScriptPackage `json:"packages"`
}

type Manifest struct {
	SchemaVersion  int            `json:"schema_version"`
	Source         SourceInfo     `json:"source"`
	Packages       []Package      `json:"packages"`
	Workspaces     []Workspace    `json:"workspaces"`
	Patches        []Patch        `json:"patches"`
	InstallScripts InstallScripts `json:"install_scripts"`
}

type rootManifest struct {
	Name                string            `json:"name"`
	Version             string            `json:"version"`
	TrustedDependencies []string          `json:"trustedDependencies"`
	PatchedDependencies map[string]string `json:"patchedDependencies"`
}

type bunWorkspace struct {
	Name    string `json:"name"`
	Version string `json:"version"`
}

type bunLock struct {
	LockfileVersion    int                        `json:"lockfileVersion"`
	ConfigVersion      int                        `json:"configVersion"`
	Workspaces         map[string]bunWorkspace    `json:"workspaces"`
	TrustedDependencies []string                  `json:"trustedDependencies"`
	PatchedDependencies map[string]string         `json:"patchedDependencies"`
	Packages           map[string]json.RawMessage `json:"packages"`
}

type bunMeta struct {
	OS               []string
	CPU              []string
	Libc             []string
	HasOS            bool
	HasCPU           bool
	HasLibc          bool
	HasInstallScript bool
}

type bunPackage struct {
	Resolution    string
	Name          string
	Version       string
	WorkspacePath string
	IsWorkspace   bool
	Integrity     string
	Meta          bunMeta
}

type sourceTree interface {
	ReadFile(rel string) ([]byte, error)
}

type dirSource struct {
	root string
}

func (s dirSource) ReadFile(rel string) ([]byte, error) {
	cleaned, err := cleanRelativePath(rel)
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
	cleaned, err := cleanRelativePath(rel)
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
	if _, ok := raw["package.json"]; !ok {
		first := ""
		for name := range raw {
			first = name
			break
		}
		segment, _, found := strings.Cut(first, "/")
		if !found || segment == "" {
			return nil, fmt.Errorf("source archive %s has no root package.json", archivePath)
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
	if _, ok := files["package.json"]; !ok {
		return nil, fmt.Errorf("source archive %s is missing package.json", archivePath)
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

func cleanRelativePath(raw string) (string, error) {
	if raw == "" {
		return "", errors.New("path must not be empty")
	}
	if strings.Contains(raw, "\\") || strings.HasPrefix(raw, "/") {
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

func parseKeySegments(key string) ([]string, error) {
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

func splitResolution(resolution string) (string, string, error) {
	index := strings.LastIndex(resolution, "@")
	if index <= 0 || index == len(resolution)-1 {
		return "", "", fmt.Errorf("invalid resolution %q", resolution)
	}
	name := resolution[:index]
	version := resolution[index+1:]
	if !packageNamePattern.MatchString(name) {
		return "", "", fmt.Errorf("invalid package name %q in resolution %q", name, resolution)
	}
	if !packageVersionPattern.MatchString(version) {
		return "", "", fmt.Errorf("invalid package version %q in resolution %q", version, resolution)
	}
	return name, version, nil
}

func splitWorkspaceResolution(resolution string) (string, string, error) {
	const marker = "@workspace:"
	index := strings.LastIndex(resolution, marker)
	if index <= 0 || index+len(marker) >= len(resolution) {
		return "", "", fmt.Errorf("invalid workspace resolution %q", resolution)
	}
	name := resolution[:index]
	workspacePath := resolution[index+len(marker):]
	if !packageNamePattern.MatchString(name) {
		return "", "", fmt.Errorf("invalid workspace name %q in resolution %q", name, resolution)
	}
	cleaned, err := cleanRelativePath(workspacePath)
	if err != nil {
		return "", "", fmt.Errorf("invalid workspace path in resolution %q: %w", resolution, err)
	}
	return name, cleaned, nil
}

func registryTarballURL(name, version string) (string, error) {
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
	return registryPrefix + name + "/-/" + base + "-" + version + ".tgz", nil
}

func validateIntegrity(value string) error {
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
	return meta, nil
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
		name, workspacePath, err := splitWorkspaceResolution(resolution)
		if err != nil {
			return bunPackage{}, fmt.Errorf("package %q: %w", key, err)
		}
		if key != name {
			return bunPackage{}, fmt.Errorf("workspace package key %q does not match name %q", key, name)
		}
		return bunPackage{
			Resolution:    resolution,
			Name:          name,
			WorkspacePath: workspacePath,
			IsWorkspace:   true,
		}, nil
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
		name, version, err := splitResolution(resolution)
		if err != nil {
			return bunPackage{}, fmt.Errorf("package %q: %w", key, err)
		}
		if err := validateIntegrity(integrity); err != nil {
			return bunPackage{}, fmt.Errorf("package %q: %w", key, err)
		}
		if _, err := parseKeySegments(key); err != nil {
			return bunPackage{}, err
		}
		return bunPackage{
			Resolution: resolution,
			Name:       name,
			Version:    version,
			Integrity:  integrity,
			Meta:       meta,
		}, nil
	default:
		return bunPackage{}, fmt.Errorf("package %q has unsupported bun.lock entry shape with %d elements", key, len(elements))
	}
}

func matchesConstraint(values []string, target string) bool {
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

func nameLibcCompatible(name string) bool {
	if buildTarget.Libc == "glibc" && strings.HasSuffix(name, "-musl") {
		return false
	}
	if buildTarget.Libc == "musl" && (strings.HasSuffix(name, "-glibc") || strings.HasSuffix(name, "-gnu")) {
		return false
	}
	return true
}

func (p bunPackage) compatible() bool {
	if p.IsWorkspace {
		return true
	}
	if !nameLibcCompatible(p.Name) {
		return false
	}
	return matchesConstraint(p.Meta.OS, buildTarget.OS) &&
		matchesConstraint(p.Meta.CPU, buildTarget.CPU) &&
		matchesConstraint(p.Meta.Libc, buildTarget.Libc)
}

func compatibleWithAncestors(key string, parsed map[string]bunPackage) (bool, error) {
	segments, err := parseKeySegments(key)
	if err != nil {
		return false, err
	}
	for i := 1; i < len(segments); i++ {
		prefix := strings.Join(segments[:i], "/")
		if parent, ok := parsed[prefix]; ok && !parent.compatible() {
			return false, nil
		}
	}
	return parsed[key].compatible(), nil
}

func destinationFor(key string, workspaceByName map[string]string) (string, error) {
	segments, err := parseKeySegments(key)
	if err != nil {
		return "", err
	}
	base := "node_modules/" + segments[0]
	if len(segments) > 1 {
		if workspacePath, ok := workspaceByName[segments[0]]; ok {
			base = workspacePath
		}
		for _, segment := range segments[1:] {
			base += "/node_modules/" + segment
		}
	}
	if _, err := cleanRelativePath(base); err != nil {
		return "", fmt.Errorf("package %q destination: %w", key, err)
	}
	return base, nil
}

func sortedUnique(values []string) []string {
	if len(values) == 0 {
		return []string{}
	}
	copied := append([]string(nil), values...)
	sort.Strings(copied)
	result := copied[:0]
	for _, value := range copied {
		if len(result) > 0 && result[len(result)-1] == value {
			continue
		}
		result = append(result, value)
	}
	return result
}

func sha256Hex(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func GenerateFromPath(sourcePath string) (Manifest, error) {
	source, err := openSource(sourcePath)
	if err != nil {
		return Manifest{}, err
	}
	rootBytes, err := source.ReadFile("package.json")
	if err != nil {
		return Manifest{}, err
	}
	var root rootManifest
	if err := json.Unmarshal(rootBytes, &root); err != nil {
		return Manifest{}, fmt.Errorf("parse package.json: %w", err)
	}
	if root.Name == "" || root.Version == "" {
		return Manifest{}, errors.New("package.json: missing name or version")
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
	rootWorkspace, ok := lock.Workspaces[""]
	if !ok {
		return Manifest{}, errors.New("bun.lock: missing root workspace entry")
	}
	if rootWorkspace.Name != root.Name {
		return Manifest{}, fmt.Errorf("bun.lock root workspace name %q does not match package.json name %q", rootWorkspace.Name, root.Name)
	}

	workspacePaths := make([]string, 0, len(lock.Workspaces))
	for workspacePath := range lock.Workspaces {
		if workspacePath != "" {
			workspacePaths = append(workspacePaths, workspacePath)
		}
	}
	sort.Strings(workspacePaths)
	workspaces := make([]Workspace, 0, len(workspacePaths))
	workspaceByName := map[string]string{}
	workspacePathByName := map[string]string{}
	for _, rawPath := range workspacePaths {
		workspacePath, err := cleanRelativePath(rawPath)
		if err != nil {
			return Manifest{}, fmt.Errorf("workspace %q: %w", rawPath, err)
		}
		if strings.HasPrefix(workspacePath, "node_modules/") {
			return Manifest{}, fmt.Errorf("workspace %q must not be under node_modules", workspacePath)
		}
		entry := lock.Workspaces[rawPath]
		if entry.Name == "" {
			return Manifest{}, fmt.Errorf("workspace %q: missing name", workspacePath)
		}
		if !packageNamePattern.MatchString(entry.Name) {
			return Manifest{}, fmt.Errorf("workspace %q: invalid name %q", workspacePath, entry.Name)
		}
		if _, exists := workspaceByName[entry.Name]; exists {
			return Manifest{}, fmt.Errorf("workspace name %q is duplicated", entry.Name)
		}
		if _, exists := workspacePathByName[workspacePath]; exists {
			return Manifest{}, fmt.Errorf("workspace path %q is duplicated", workspacePath)
		}
		manifestBytes, err := source.ReadFile(workspacePath + "/package.json")
		if err != nil {
			return Manifest{}, fmt.Errorf("workspace %q: %w", workspacePath, err)
		}
		var manifest rootManifest
		if err := json.Unmarshal(manifestBytes, &manifest); err != nil {
			return Manifest{}, fmt.Errorf("workspace %q package.json: %w", workspacePath, err)
		}
		if manifest.Name != entry.Name {
			return Manifest{}, fmt.Errorf("workspace %q package.json name %q does not match bun.lock name %q", workspacePath, manifest.Name, entry.Name)
		}
		if manifest.Version != entry.Version {
			return Manifest{}, fmt.Errorf("workspace %q package.json version %q does not match bun.lock version %q", workspacePath, manifest.Version, entry.Version)
		}
		workspaceByName[entry.Name] = workspacePath
		workspacePathByName[workspacePath] = entry.Name
		workspaces = append(workspaces, Workspace{
			Name:    entry.Name,
			Path:    workspacePath,
			Link:    "node_modules/" + entry.Name,
			Version: entry.Version,
		})
	}

	packageKeys := make([]string, 0, len(lock.Packages))
	for key := range lock.Packages {
		packageKeys = append(packageKeys, key)
	}
	sort.Strings(packageKeys)
	parsed := make(map[string]bunPackage, len(packageKeys))
	for _, key := range packageKeys {
		entry, err := parseBunPackage(key, lock.Packages[key])
		if err != nil {
			return Manifest{}, err
		}
		parsed[key] = entry
	}
	for _, workspace := range workspaces {
		entry, ok := parsed[workspace.Name]
		if !ok || !entry.IsWorkspace {
			return Manifest{}, fmt.Errorf("workspace %q is missing its bun.lock workspace package entry", workspace.Name)
		}
		if entry.WorkspacePath != workspace.Path {
			return Manifest{}, fmt.Errorf("workspace %q path %q does not match bun.lock workspace resolution %q", workspace.Name, workspace.Path, entry.WorkspacePath)
		}
	}
	for _, entry := range parsed {
		if !entry.IsWorkspace {
			continue
		}
		workspacePath, ok := workspaceByName[entry.Name]
		if !ok {
			return Manifest{}, fmt.Errorf("bun.lock workspace package %q has no workspace manifest", entry.Name)
		}
		if workspacePath != entry.WorkspacePath {
			return Manifest{}, fmt.Errorf("bun.lock workspace package %q path %q does not match workspace path %q", entry.Name, entry.WorkspacePath, workspacePath)
		}
	}

	patches := make([]Patch, 0, len(lock.PatchedDependencies))
	patchKeys := make([]string, 0, len(lock.PatchedDependencies))
	for key := range lock.PatchedDependencies {
		patchKeys = append(patchKeys, key)
	}
	sort.Strings(patchKeys)
	patchByPackage := map[string]Patch{}
	for _, patchKey := range patchKeys {
		name, version, err := splitResolution(patchKey)
		if err != nil {
			return Manifest{}, fmt.Errorf("patched dependency %q: %w", patchKey, err)
		}
		patchPath := lock.PatchedDependencies[patchKey]
		cleanedPatchPath, err := cleanRelativePath(patchPath)
		if err != nil {
			return Manifest{}, fmt.Errorf("patched dependency %q: %w", patchKey, err)
		}
		if !strings.HasPrefix(cleanedPatchPath, "patches/") {
			return Manifest{}, fmt.Errorf("patched dependency %q patch %q must be under patches/", patchKey, cleanedPatchPath)
		}
		declared, ok := root.PatchedDependencies[patchKey]
		if !ok || declared != cleanedPatchPath {
			return Manifest{}, fmt.Errorf("patched dependency %q patch %q is not declared in package.json", patchKey, cleanedPatchPath)
		}
		patchBytes, err := source.ReadFile(cleanedPatchPath)
		if err != nil {
			return Manifest{}, fmt.Errorf("patched dependency %q: %w", patchKey, err)
		}
		patch := Patch{
			Package: patchKey,
			Name:    name,
			Version: version,
			Path:    cleanedPatchPath,
			SHA256:  sha256Hex(patchBytes),
		}
		patches = append(patches, patch)
		patchByPackage[patchKey] = patch
	}

	packages := make([]Package, 0, len(parsed))
	seenDest := map[string]string{}
	for _, key := range packageKeys {
		entry := parsed[key]
		if entry.IsWorkspace {
			continue
		}
		compatible, err := compatibleWithAncestors(key, parsed)
		if err != nil {
			return Manifest{}, err
		}
		if !compatible {
			continue
		}
		dest, err := destinationFor(key, workspaceByName)
		if err != nil {
			return Manifest{}, err
		}
		if existing, duplicate := seenDest[dest]; duplicate {
			return Manifest{}, fmt.Errorf("duplicate package destination %q for %q and %q", dest, existing, key)
		}
		seenDest[dest] = key
		url, err := registryTarballURL(entry.Name, entry.Version)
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
			Mode:             packageModeFull,
			HasInstallScript: entry.Meta.HasInstallScript,
		}
		if entry.Meta.HasOS || entry.Meta.HasCPU || entry.Meta.HasLibc {
			pkg.Platform = &PlatformFilter{
				OS:   entry.Meta.OS,
				CPU:  entry.Meta.CPU,
				Libc: entry.Meta.Libc,
			}
		}
		if patch, ok := patchByPackage[entry.Name+"@"+entry.Version]; ok {
			pkg.Patch = patch.Path
		}
		packages = append(packages, pkg)
	}
	usedPatches := map[string]bool{}
	for _, pkg := range packages {
		if pkg.Patch != "" {
			usedPatches[pkg.Name+"@"+pkg.Version] = true
		}
	}
	for _, patch := range patches {
		if !usedPatches[patch.Package] {
			return Manifest{}, fmt.Errorf("patched dependency %q does not match any target-compatible package", patch.Package)
		}
	}

	installPackages := make([]InstallScriptPackage, 0)
	for _, pkg := range packages {
		if !pkg.HasInstallScript {
			continue
		}
		installPackages = append(installPackages, InstallScriptPackage{
			Key:         pkg.Key,
			Name:        pkg.Name,
			Version:     pkg.Version,
			Dest:        pkg.Dest,
			Disposition: installScriptDispose,
		})
	}
	trusted := sortedUnique(lock.TrustedDependencies)
	for _, dependency := range trusted {
		if dependency == "" {
			return Manifest{}, errors.New("bun.lock trustedDependencies contains an empty name")
		}
	}
	declaredTrusted := sortedUnique(root.TrustedDependencies)
	for _, dependency := range declaredTrusted {
		if dependency == "" {
			return Manifest{}, errors.New("package.json trustedDependencies contains an empty name")
		}
	}

	manifest := Manifest{
		SchemaVersion: manifestSchemaVersion,
		Source: SourceInfo{
			Name:              root.Name,
			Version:           root.Version,
			LockfileVersion:   lock.LockfileVersion,
			ConfigVersion:     lock.ConfigVersion,
			LockSHA256:        sha256Hex(lockBytes),
			PackageJSONSHA256: sha256Hex(rootBytes),
			Target:            buildTarget,
		},
		Packages:   packages,
		Workspaces: workspaces,
		Patches:    patches,
		InstallScripts: InstallScripts{
			Policy:                      installScriptPolicy,
			TrustedDependencies:         trusted,
			DeclaredTrustedDependencies: declaredTrusted,
			Packages:                    installPackages,
		},
	}
	if err := ValidateManifest(manifest); err != nil {
		return Manifest{}, err
	}
	return manifest, nil
}

func ValidateJSON(data []byte) error {
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	var manifest Manifest
	if err := decoder.Decode(&manifest); err != nil {
		return fmt.Errorf("decode manifest: %w", err)
	}
	var extra interface{}
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return errors.New("decode manifest: trailing data")
	}
	return ValidateManifest(manifest)
}

func ValidateManifest(manifest Manifest) error {
	violations := []string{}
	add := func(format string, args ...interface{}) {
		violations = append(violations, fmt.Sprintf(format, args...))
	}
	if manifest.SchemaVersion != manifestSchemaVersion {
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

	seenDest := map[string]string{}
	seenKeys := map[string]bool{}
	patchByPackage := map[string]Patch{}
	for _, patch := range manifest.Patches {
		if _, exists := patchByPackage[patch.Package]; exists {
			add("patches: duplicate package %q", patch.Package)
		}
		patchByPackage[patch.Package] = patch
	}
	usedPatches := map[string]bool{}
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
		segments, err := parseKeySegments(pkg.Key)
		if err != nil {
			add("packages: %v", err)
		}
		if !packageNamePattern.MatchString(pkg.Name) {
			add("package %q: invalid name %q", pkg.Key, pkg.Name)
		}
		if !packageVersionPattern.MatchString(pkg.Version) {
			add("package %q: invalid version %q", pkg.Key, pkg.Version)
		}
		expectedURL, urlErr := registryTarballURL(pkg.Name, pkg.Version)
		if urlErr != nil {
			add("package %q: %v", pkg.Key, urlErr)
		} else if pkg.URL == "" {
			add("package %q: missing url", pkg.Key)
		} else if pkg.URL != expectedURL {
			add("package %q: url %q does not match pinned registry URL %q", pkg.Key, pkg.URL, expectedURL)
		}
		if err := validateIntegrity(pkg.Integrity); err != nil {
			add("package %q: %v", pkg.Key, err)
		}
		if pkg.Mode != packageModeFull {
			add("package %q: unsupported extraction mode %q", pkg.Key, pkg.Mode)
		}
		cleanedDest, err := cleanRelativePath(pkg.Dest)
		if err != nil {
			add("package %q destination: %v", pkg.Key, err)
		} else {
			if !strings.HasPrefix(cleanedDest, "node_modules/") && !strings.Contains(cleanedDest, "/node_modules/") {
				add("package %q destination %q must include node_modules", pkg.Key, cleanedDest)
			}
			if len(segments) > 0 && !strings.HasSuffix(cleanedDest, "/"+segments[len(segments)-1]) {
				add("package %q destination %q must end with %q", pkg.Key, cleanedDest, segments[len(segments)-1])
			}
			if existing, duplicate := seenDest[cleanedDest]; duplicate {
				add("packages: duplicate destination %q for %q and %q", cleanedDest, existing, pkg.Key)
			} else {
				seenDest[cleanedDest] = pkg.Key
			}
		}
		if pkg.Platform != nil {
			fields := []struct {
				name   string
				values []string
				target string
			}{
				{"os", pkg.Platform.OS, manifest.Source.Target.OS},
				{"cpu", pkg.Platform.CPU, manifest.Source.Target.CPU},
				{"libc", pkg.Platform.Libc, manifest.Source.Target.Libc},
			}
			for _, field := range fields {
				for _, value := range field.values {
					if value == "" {
						add("package %q: platform.%s contains an empty value", pkg.Key, field.name)
					}
				}
				if manifest.Source.Target.OS != "" && manifest.Source.Target.CPU != "" && manifest.Source.Target.Libc != "" && !matchesConstraint(field.values, field.target) {
					add("package %q: platform.%s %v is incompatible with target %s", pkg.Key, field.name, field.values, field.target)
				}
			}
		}
		if pkg.Patch != "" {
			resolution := pkg.Name + "@" + pkg.Version
			patch, ok := patchByPackage[resolution]
			if !ok {
				add("package %q: patch %q has no matching patch entry", pkg.Key, pkg.Patch)
			} else if patch.Path != pkg.Patch {
				add("package %q: patch %q does not match patch entry path %q", pkg.Key, pkg.Patch, patch.Path)
			} else {
				usedPatches[resolution] = true
			}
		}
	}

	previousPath := ""
	seenWorkspaceNames := map[string]bool{}
	seenLinks := map[string]bool{}
	for index, workspace := range manifest.Workspaces {
		if index > 0 && workspace.Path <= previousPath {
			add("workspaces: path %q is not strictly sorted", workspace.Path)
		}
		previousPath = workspace.Path
		if !packageNamePattern.MatchString(workspace.Name) {
			add("workspace %q: invalid name", workspace.Path)
		}
		if seenWorkspaceNames[workspace.Name] {
			add("workspaces: duplicate name %q", workspace.Name)
		}
		seenWorkspaceNames[workspace.Name] = true
		if cleanedPath, err := cleanRelativePath(workspace.Path); err != nil {
			add("workspace %q: %v", workspace.Path, err)
		} else if strings.HasPrefix(cleanedPath, "node_modules/") {
			add("workspace %q: must not be under node_modules", workspace.Path)
		}
		expectedLink := "node_modules/" + workspace.Name
		if workspace.Link != expectedLink {
			add("workspace %q: link %q must be %q", workspace.Name, workspace.Link, expectedLink)
		}
		if seenLinks[workspace.Link] {
			add("workspaces: duplicate link %q", workspace.Link)
		}
		seenLinks[workspace.Link] = true
		if workspace.Version != "" && !packageVersionPattern.MatchString(workspace.Version) {
			add("workspace %q: invalid version %q", workspace.Name, workspace.Version)
		}
	}

	previousPatch := ""
	for index, patch := range manifest.Patches {
		if index > 0 && patch.Package <= previousPatch {
			add("patches: package %q is not strictly sorted", patch.Package)
		}
		previousPatch = patch.Package
		name, version, err := splitResolution(patch.Package)
		if err != nil {
			add("patch %q: %v", patch.Package, err)
		} else {
			if patch.Name != name || patch.Version != version {
				add("patch %q: name/version fields do not match package", patch.Package)
			}
		}
		cleanedPatchPath, err := cleanRelativePath(patch.Path)
		if err != nil {
			add("patch %q: %v", patch.Package, err)
		} else if !strings.HasPrefix(cleanedPatchPath, "patches/") {
			add("patch %q: path %q must be under patches/", patch.Package, cleanedPatchPath)
		}
		if !sha256HexPattern.MatchString(patch.SHA256) {
			add("patch %q: sha256 must be 64 lowercase hex characters", patch.Package)
		}
		if !usedPatches[patch.Package] {
			add("patch %q: no package references this patch", patch.Package)
		}
	}

	if manifest.InstallScripts.Policy != installScriptPolicy {
		add("install_scripts.policy must be %q", installScriptPolicy)
	}
	for _, list := range []struct {
		name   string
		values []string
	}{
		{"install_scripts.trusted_dependencies", manifest.InstallScripts.TrustedDependencies},
		{"install_scripts.declared_trusted_dependencies", manifest.InstallScripts.DeclaredTrustedDependencies},
	} {
		previous := ""
		for index, value := range list.values {
			if value == "" {
				add("%s: contains an empty name", list.name)
			}
			if index > 0 && value <= previous {
				add("%s: %q is not strictly sorted", list.name, value)
			}
			previous = value
		}
	}
	installByKey := map[string]InstallScriptPackage{}
	previousInstallKey := ""
	for index, entry := range manifest.InstallScripts.Packages {
		if index > 0 && entry.Key <= previousInstallKey {
			add("install_scripts.packages: key %q is not strictly sorted", entry.Key)
		}
		previousInstallKey = entry.Key
		if _, exists := installByKey[entry.Key]; exists {
			add("install_scripts.packages: duplicate key %q", entry.Key)
		}
		installByKey[entry.Key] = entry
		if entry.Disposition != installScriptDispose {
			add("install_scripts.packages %q: disposition must be %q", entry.Key, installScriptDispose)
		}
		pkg, ok := packageByKey[entry.Key]
		if !ok {
			add("install_scripts.packages %q: no matching package", entry.Key)
			continue
		}
		if entry.Name != pkg.Name || entry.Version != pkg.Version || entry.Dest != pkg.Dest {
			add("install_scripts.packages %q: name/version/dest do not match package", entry.Key)
		}
		if !pkg.HasInstallScript {
			add("install_scripts.packages %q: package is not marked has_install_script", entry.Key)
		}
	}
	for _, pkg := range manifest.Packages {
		if pkg.HasInstallScript {
			entry, ok := installByKey[pkg.Key]
			if !ok {
				add("package %q: has_install_script is missing from install_scripts.packages", pkg.Key)
			} else if entry.Disposition != installScriptDispose {
				add("package %q: install script disposition must be %q", pkg.Key, installScriptDispose)
			}
		}
	}
	if len(violations) > 0 {
		return errors.New(strings.Join(violations, "; "))
	}
	return nil
}

func MarshalManifest(manifest Manifest) ([]byte, error) {
	var output bytes.Buffer
	encoder := json.NewEncoder(&output)
	encoder.SetEscapeHTML(false)
	encoder.SetIndent("", "  ")
	if err := encoder.Encode(manifest); err != nil {
		return nil, err
	}
	return output.Bytes(), nil
}
