package main

import (
	"fmt"
	"os"
	"path"
	"regexp"
	"strings"
)

var (
	oldFileHeader = regexp.MustCompile(`^\*\*\* `)
	newFileHeader = regexp.MustCompile(`^--- `)
	oldHunkHeader = regexp.MustCompile(`^\*\*\* (\d+)(?:,(\d+))? \*+$`)
	newHunkHeader = regexp.MustCompile(`^--- (\d+)(?:,(\d+))? -+$`)
)

type line struct {
	prefix  byte
	content string
}

type hunk struct {
	oldStart int
	newStart int
	oldLines []line
	newLines []line
}

type filePatch struct {
	path  string
	hunks []hunk
}

func parseRangeHeader(re *regexp.Regexp, text string) (start, count int, err error) {
	match := re.FindStringSubmatch(text)
	if match == nil {
		return 0, 0, fmt.Errorf("not a range header: %q", text)
	}
	var end int
	if _, err := fmt.Sscanf(match[1], "%d", &start); err != nil {
		return 0, 0, fmt.Errorf("parse range start in %q: %w", text, err)
	}
	if match[2] == "" {
		return start, 1, nil
	}
	if _, err := fmt.Sscanf(match[2], "%d", &end); err != nil {
		return 0, 0, fmt.Errorf("parse range end in %q: %w", text, err)
	}
	if end < start {
		return 0, 0, fmt.Errorf("range end precedes start in %q", text)
	}
	return start, end - start + 1, nil
}

func headerField(lineText, prefix string) string {
	rest := strings.TrimPrefix(lineText, prefix)
	if tab := strings.IndexByte(rest, '\t'); tab >= 0 {
		rest = rest[:tab]
	}
	return strings.TrimSpace(rest)
}

func parseFileHeaderPath(lineText, prefix string) (string, error) {
	rest := headerField(lineText, prefix)
	if rest == "" {
		return "", fmt.Errorf("empty path in header %q", lineText)
	}
	cleaned := path.Clean(rest)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "/") || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("unsafe path %q in header %q", rest, lineText)
	}
	return cleaned, nil
}

func normalizeOldPath(lineText string) (string, error) {
	raw := headerField(lineText, "*** ")
	if raw == "" {
		return "", fmt.Errorf("empty path in header %q", lineText)
	}
	raw = strings.TrimPrefix(raw, "a/")
	raw = strings.TrimPrefix(raw, "b/")
	raw = strings.TrimPrefix(raw, "../")
	cleaned := path.Clean(raw)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "/") || strings.HasPrefix(cleaned, "../") {
		return "", fmt.Errorf("unsafe old path %q in header %q", raw, lineText)
	}
	parts := strings.Split(cleaned, "/")
	if len(parts) < 2 {
		return "", fmt.Errorf("old path %q lacks a root directory", raw)
	}
	return path.Clean(strings.Join(parts[1:], "/")), nil
}

func trimTrailingEmpty(raw []string, expected int) []string {
	for len(raw) > expected && raw[len(raw)-1] == "" {
		raw = raw[:len(raw)-1]
	}
	return raw
}

func parseLines(raw []string, allowed string) ([]line, error) {
	out := make([]line, 0, len(raw))
	for _, text := range raw {
		if text == "" {
			out = append(out, line{prefix: ' ', content: ""})
			continue
		}
		if text == " " {
			out = append(out, line{prefix: ' ', content: ""})
			continue
		}
		if len(text) < 2 || text[1] != ' ' {
			return nil, fmt.Errorf("malformed context-diff line %q", text)
		}
		prefix := text[0]
		if !strings.ContainsRune(allowed, rune(prefix)) {
			return nil, fmt.Errorf("unexpected line prefix %q in %q", prefix, text)
		}
		out = append(out, line{prefix: prefix, content: text[2:]})
	}
	return out, nil
}

func parseHunk(lines []string, start int) (hunk, int, error) {
	if lines[start] != "***************" {
		return hunk{}, start, fmt.Errorf("expected hunk marker at line %d", start+1)
	}
	i := start + 1
	var h hunk
	oldHasRange := false
	oldRangeStart, oldRangeCount := 0, 0
	if i < len(lines) && oldHunkHeader.MatchString(lines[i]) {
		var err error
		oldRangeStart, oldRangeCount, err = parseRangeHeader(oldHunkHeader, lines[i])
		if err != nil {
			return hunk{}, start, fmt.Errorf("line %d: %w", i+1, err)
		}
		oldHasRange = true
		h.oldStart = oldRangeStart
		i++
	}
	oldRaw := make([]string, 0)
	for i < len(lines) && !newHunkHeader.MatchString(lines[i]) {
		if oldHunkHeader.MatchString(lines[i]) || lines[i] == "***************" {
			return hunk{}, start, fmt.Errorf("line %d: missing new range header", i+1)
		}
		oldRaw = append(oldRaw, lines[i])
		i++
	}
	if i >= len(lines) {
		return hunk{}, start, fmt.Errorf("hunk starting at line %d lacks a new range header", start+1)
	}
	newStart, newRangeCount, err := parseRangeHeader(newHunkHeader, lines[i])
	if err != nil {
		return hunk{}, start, fmt.Errorf("line %d: %w", i+1, err)
	}
	h.newStart = newStart
	i++
	newRaw := make([]string, 0)
	for i < len(lines) {
		if lines[i] == "***************" || oldFileHeader.MatchString(lines[i]) {
			break
		}
		newRaw = append(newRaw, lines[i])
		i++
	}
	oldExpected := 0
	if oldHasRange {
		oldExpected = oldRangeCount
	}
	oldRaw = trimTrailingEmpty(oldRaw, oldExpected)
	newRaw = trimTrailingEmpty(newRaw, newRangeCount)
	oldLines, err := parseLines(oldRaw, " -!")
	if err != nil {
		return hunk{}, start, fmt.Errorf("old section of hunk at line %d: %w", start+1, err)
	}
	newLines, err := parseLines(newRaw, " +!")
	if err != nil {
		return hunk{}, start, fmt.Errorf("new section of hunk at line %d: %w", start+1, err)
	}
	if len(oldLines) == 0 && len(newLines) > 0 {
		oldLines = make([]line, 0, len(newLines))
		for _, nl := range newLines {
			switch nl.prefix {
			case ' ':
				oldLines = append(oldLines, line{prefix: ' ', content: nl.content})
			case '+':
			default:
				return hunk{}, start, fmt.Errorf("cannot reconstruct old section from changed line %q", nl.prefix)
			}
		}
	}
	if len(newLines) == 0 && len(oldLines) > 0 {
		newLines = make([]line, 0, len(oldLines))
		for _, ol := range oldLines {
			switch ol.prefix {
			case ' ':
				newLines = append(newLines, line{prefix: ' ', content: ol.content})
			case '-':
			default:
				return hunk{}, start, fmt.Errorf("cannot reconstruct new section from changed line %q", ol.prefix)
			}
		}
	}
	if oldHasRange {
		if oldRangeCount != len(oldLines) {
			return hunk{}, start, fmt.Errorf("hunk old range count %d does not match %d lines", oldRangeCount, len(oldLines))
		}
	} else if len(oldLines) > 0 {
		return hunk{}, start, fmt.Errorf("hunk at line %d has no old range header", start+1)
	}
	if newRangeCount != len(newLines) {
		return hunk{}, start, fmt.Errorf("hunk new range count %d does not match %d lines", newRangeCount, len(newLines))
	}
	if len(oldLines) == 0 || len(newLines) == 0 {
		return hunk{}, start, fmt.Errorf("hunk at line %d has an empty side", start+1)
	}
	h.oldLines = oldLines
	h.newLines = newLines
	return h, i, nil
}

func parsePatch(text string) ([]filePatch, error) {
	lines := strings.Split(text, "\n")
	if len(lines) > 0 && lines[len(lines)-1] == "" {
		lines = lines[:len(lines)-1]
	}
	for index, l := range lines {
		if strings.HasSuffix(l, "\r") {
			lines[index] = strings.TrimSuffix(l, "\r")
		}
	}
	patches := make([]filePatch, 0)
	i := 0
	for i < len(lines) {
		if !oldFileHeader.MatchString(lines[i]) {
			i++
			continue
		}
		if oldHunkHeader.MatchString(lines[i]) {
			return nil, fmt.Errorf("line %d: hunk outside file header", i+1)
		}
		oldPath, err := normalizeOldPath(lines[i])
		if err != nil {
			return nil, fmt.Errorf("line %d: %w", i+1, err)
		}
		i++
		if i >= len(lines) || !newFileHeader.MatchString(lines[i]) || newHunkHeader.MatchString(lines[i]) {
			return nil, fmt.Errorf("line %d: missing new file header after %q", i+1, lines[i-1])
		}
		newPath, err := parseFileHeaderPath(lines[i], "--- ")
		if err != nil {
			return nil, fmt.Errorf("line %d: %w", i+1, err)
		}
		if oldPath != newPath {
			return nil, fmt.Errorf("line %d: old path %q and new path %q disagree", i+1, oldPath, newPath)
		}
		i++
		fp := filePatch{path: newPath}
		for i < len(lines) {
			if lines[i] == "" {
				i++
				continue
			}
			if lines[i] != "***************" {
				break
			}
			h, next, err := parseHunk(lines, i)
			if err != nil {
				return nil, err
			}
			fp.hunks = append(fp.hunks, h)
			i = next
		}
		if len(fp.hunks) == 0 {
			return nil, fmt.Errorf("file %q contains no hunks", fp.path)
		}
		patches = append(patches, fp)
	}
	if len(patches) == 0 {
		return nil, fmt.Errorf("no context-diff file sections found")
	}
	return patches, nil
}

func renderHunk(h hunk) ([]string, error) {
	out := make([]string, 0)
	oi, ni := 0, 0
	for oi < len(h.oldLines) || ni < len(h.newLines) {
		if oi < len(h.oldLines) && ni < len(h.newLines) && h.oldLines[oi].prefix == ' ' && h.newLines[ni].prefix == ' ' {
			if h.oldLines[oi].content != h.newLines[ni].content {
				return nil, fmt.Errorf("context lines differ at old line %d and new line %d", h.oldStart+oi, h.newStart+ni)
			}
			out = append(out, " "+h.oldLines[oi].content)
			oi++
			ni++
			continue
		}
		startO, startN := oi, ni
		for oi < len(h.oldLines) && h.oldLines[oi].prefix != ' ' {
			out = append(out, "-"+h.oldLines[oi].content)
			oi++
		}
		for ni < len(h.newLines) && h.newLines[ni].prefix != ' ' {
			out = append(out, "+"+h.newLines[ni].content)
			ni++
		}
		if oi == startO && ni == startN {
			return nil, fmt.Errorf("cannot align hunk sections at old line %d and new line %d", h.oldStart+oi, h.newStart+ni)
		}
	}
	return out, nil
}

func convertContextPatch(text string) (string, error) {
	patches, err := parsePatch(text)
	if err != nil {
		return "", err
	}
	var out strings.Builder
	for index, fp := range patches {
		if index > 0 {
			out.WriteByte('\n')
		}
		fmt.Fprintf(&out, "--- a/%s\n+++ b/%s\n", fp.path, fp.path)
		for _, h := range fp.hunks {
			fmt.Fprintf(&out, "@@ -%d,%d +%d,%d @@\n", h.oldStart, len(h.oldLines), h.newStart, len(h.newLines))
			lines, err := renderHunk(h)
			if err != nil {
				return "", fmt.Errorf("%s: %w", fp.path, err)
			}
			for _, l := range lines {
				out.WriteString(l)
				out.WriteByte('\n')
			}
		}
	}
	return out.String(), nil
}

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: bash_patch <input-context-diff> <output-unified-diff>")
		os.Exit(2)
	}
	data, err := os.ReadFile(os.Args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, "bash_patch:", err)
		os.Exit(1)
	}
	converted, err := convertContextPatch(string(data))
	if err != nil {
		fmt.Fprintln(os.Stderr, "bash_patch:", err)
		os.Exit(1)
	}
	if err := os.WriteFile(os.Args[2], []byte(converted), 0o644); err != nil {
		fmt.Fprintln(os.Stderr, "bash_patch:", err)
		os.Exit(1)
	}
}
