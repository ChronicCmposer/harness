package main

import (
	"os"
	"regexp"
	"sort"
	"strings"
	"testing"
)

func TestLibmcpOpencodeArchiveLayout(t *testing.T) {
	args := positionalArgs(os.Args[1:])
	if len(args) != 3 {
		t.Fatalf("expected archive, build info, and bundle inputs, got %v", args)
	}
	archivePath := resolveRunfile(t, args[0])
	inputPaths := map[string]string{
		"BUILD-INFO.txt":     resolveRunfile(t, args[1]),
		"libmcp-opencode.js": resolveRunfile(t, args[2]),
	}
	entries := readArchive(t, archivePath)
	names := make([]string, 0, len(entries))
	for name := range entries {
		names = append(names, name)
	}
	sort.Strings(names)
	expected := []string{"BUILD-INFO.txt", "libmcp-opencode.js"}
	if strings.Join(names, "\n") != strings.Join(expected, "\n") {
		t.Fatalf("archive entries = %v, want %v", names, expected)
	}
	for name, path := range inputPaths {
		requireFile(t, entries, name, readFile(t, path))
	}
	bundle := string(entries["libmcp-opencode.js"].data)
	for _, needle := range []string{
		"createMcpDiscoveryPlugin",
		"ServiceDiscovery",
		"resolveMdnsService",
		"MCP_PROTOCOL",
		"node:dgram",
		"2026-07-28",
	} {
		if !strings.Contains(bundle, needle) {
			t.Fatalf("libmcp-opencode.js missing %q", needle)
		}
	}
	for _, forbidden := range []string{
		"hue-lights",
		"Hue Lights MCP",
		"_hue-lights-mcp",
		"hue.scheduled_job.finished",
	} {
		if strings.Contains(bundle, forbidden) {
			t.Fatalf("libmcp-opencode.js unexpectedly contains %q", forbidden)
		}
	}
	manifest := string(entries["BUILD-INFO.txt"].data)
	lines := strings.Split(strings.TrimSuffix(manifest, "\n"), "\n")
	if len(lines) != 2 {
		t.Fatalf("BUILD-INFO.txt = %q, want two lines", manifest)
	}
	tagPattern := regexp.MustCompile(`^v[0-9]+\.[0-9]+\.[0-9]+$`)
	commitPattern := regexp.MustCompile(`^[0-9a-f]{40}$`)
	tag, ok := strings.CutPrefix(lines[0], "GIT_TAG=")
	if !ok || (tag != "unknown" && !tagPattern.MatchString(tag)) {
		t.Fatalf("BUILD-INFO.txt GIT_TAG line = %q", lines[0])
	}
	commit, ok := strings.CutPrefix(lines[1], "GIT_COMMIT=")
	if !ok || (commit != "unknown" && !commitPattern.MatchString(commit)) {
		t.Fatalf("BUILD-INFO.txt GIT_COMMIT line = %q", lines[1])
	}
}
