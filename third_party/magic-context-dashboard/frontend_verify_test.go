package main

import (
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"testing"
)

func locateRunfile(t *testing.T, rel string) string {
	t.Helper()
	candidates := []string{}
	if runfiles := os.Getenv("TEST_SRCDIR"); runfiles != "" {
		if workspace := os.Getenv("TEST_WORKSPACE"); workspace != "" {
			candidates = append(candidates, filepath.Join(runfiles, workspace, rel))
		}
		candidates = append(candidates, filepath.Join(runfiles, "_main", rel))
	}
	candidates = append(candidates, rel, filepath.Join("..", "..", rel))
	for _, candidate := range candidates {
		if _, err := os.Stat(candidate); err == nil {
			return candidate
		}
	}
	t.Fatalf("unable to locate runfile %s (tried %v)", rel, candidates)
	return ""
}

func TestGeneratedAssetModuleMatchesDistTree(t *testing.T) {
	assetsRS := locateRunfile(t, filepath.Join("third_party", "magic-context-dashboard", "frontend_assets.rs"))
	distDir := locateRunfile(t, filepath.Join("third_party", "magic-context-dashboard", "frontend.dist"))
	moduleData, err := os.ReadFile(assetsRS)
	if err != nil {
		t.Fatal(err)
	}
	module := string(moduleData)
	for _, fragment := range []string{
		"pub struct Asset",
		"pub data: &'static [u8]",
		"pub content_type: &'static str",
		"pub fn get(path: &str) -> Option<Asset>",
		"_ => None,",
	} {
		if !strings.Contains(module, fragment) {
			t.Fatalf("generated module is missing %q", fragment)
		}
	}
	if strings.Contains(module, "//") || strings.Contains(module, "/*") {
		t.Fatal("generated module must not contain comments")
	}
	armPattern := regexp.MustCompile(`(?m)^        "([^"]+)" => Some\(Asset \{$`)
	includePattern := regexp.MustCompile(`(?m)^            data: include_bytes!\("([^"]+)"\),$`)
	contentTypePattern := regexp.MustCompile(`(?m)^            content_type: "([^"]+)",$`)
	matches := armPattern.FindAllStringSubmatch(module, -1)
	includes := includePattern.FindAllStringSubmatch(module, -1)
	contentTypes := contentTypePattern.FindAllStringSubmatch(module, -1)
	if len(matches) == 0 || len(matches) != len(includes) || len(matches) != len(contentTypes) {
		t.Fatalf("unexpected generated table sizes: arms=%d includes=%d types=%d", len(matches), len(includes), len(contentTypes))
	}
	modulePaths := []string{}
	for index, match := range matches {
		relative := match[1]
		modulePaths = append(modulePaths, relative)
		includePath := includes[index][1]
		if includePath != "frontend.dist/"+relative {
			t.Fatalf("asset %q include path %q does not point at frontend.dist/%s", relative, includePath, relative)
		}
		info, err := os.Stat(filepath.Join(distDir, filepath.FromSlash(relative)))
		if err != nil {
			t.Fatalf("asset %q missing from dist: %v", relative, err)
		}
		if !info.Mode().IsRegular() || info.Size() == 0 {
			t.Fatalf("asset %q must be a non-empty regular file", relative)
		}
		if relative == "index.html" && contentTypes[index][1] != "text/html; charset=utf-8" {
			t.Fatalf("index.html content type is %q", contentTypes[index][1])
		}
	}
	distPaths := []string{}
	err = filepath.WalkDir(distDir, func(path string, entry os.DirEntry, walkErr error) error {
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
		distPaths = append(distPaths, filepath.ToSlash(relative))
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
	sort.Strings(modulePaths)
	sort.Strings(distPaths)
	if strings.Join(modulePaths, ",") != strings.Join(distPaths, ",") {
		t.Fatalf("module paths %v differ from dist paths %v", modulePaths, distPaths)
	}
	indexData, err := os.ReadFile(filepath.Join(distDir, "index.html"))
	if err != nil {
		t.Fatal(err)
	}
	index := string(indexData)
	for _, fragment := range []string{`src="/assets/theme-boot.js"`, `src="/assets/index-`, `href="/assets/index-`} {
		if !strings.Contains(index, fragment) {
			t.Fatalf("index.html is missing root-absolute asset reference %q", fragment)
		}
	}
}
