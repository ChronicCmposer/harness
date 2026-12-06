// Command verifier validates a third-party pin and its Bazel integration files.
//
// Usage:
//
//	verifier <pin.json> <overlay-BUILD> <project-BUILD.bazel> <module-extension.bzl>
//
// It prints every violation it finds, one per line, to stderr and exits 1 when
// any check fails. Usage errors exit 2.
package main

import (
	"encoding/json"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"unicode"
)

const usage = "usage: verifier <pin.json> <overlay-BUILD> <project-BUILD.bazel> <module-extension.bzl>"

var (
	namePattern               = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9._-]*$`)
	ownerRepoComponentPattern = regexp.MustCompile(`^[A-Za-z0-9](?:[A-Za-z0-9._-]*[A-Za-z0-9])?$`)
	sha256Pattern             = regexp.MustCompile(`^[0-9a-f]{64}$`)

	ctxFilePattern         = regexp.MustCompile(`ctx\s*\.\s*file\s*\(`)
	downloadExtractPattern = regexp.MustCompile(`ctx\s*\.\s*download_and_extract\s*\(`)
	jsonDecodePattern      = regexp.MustCompile(`json\s*\.\s*decode\s*\(`)
	ctxReadPattern         = regexp.MustCompile(`ctx\s*\.\s*read\s*\(`)
)

// nonRuleHelpers are function calls that may appear in a BUILD file without
// being a rule or macro invocation.
var nonRuleHelpers = map[string]bool{
	"package":       true,
	"load":          true,
	"exports_files": true,
	"glob":          true,
	"select":        true,
	"fail":          true,
	"print":         true,
	"range":         true,
	"len":           true,
	"str":           true,
	"list":          true,
	"dict":          true,
}

type input struct {
	path string
	data []byte
	ok   bool
}

func main() {
	if len(os.Args) != 5 {
		fmt.Fprintln(os.Stderr, usage)
		os.Exit(2)
	}

	violations := verify(os.Args[1:])
	if len(violations) == 0 {
		return
	}
	for _, violation := range violations {
		fmt.Fprintln(os.Stderr, violation)
	}
	os.Exit(1)
}

func verify(paths []string) []string {
	inputs, violations := loadInputs(paths)
	pin, overlay, project, extension := inputs[0], inputs[1], inputs[2], inputs[3]

	pinBase := filepath.Base(paths[0])
	overlayBase := filepath.Base(paths[1])
	extensionBase := filepath.Base(paths[3])

	if pin.ok {
		violations = append(violations, checkPin(pin.path, pin.data)...)
	}
	if overlay.ok {
		violations = append(violations, checkOverlay(overlay.path, overlay.data)...)
	}
	if project.ok {
		required := []string{pinBase, overlayBase, extensionBase}
		violations = append(violations, checkProject(project.path, project.data, required)...)
	}
	if extension.ok {
		violations = append(violations, checkExtension(extension.path, extension.data, pinBase, overlayBase)...)
	}
	return violations
}

func loadInputs(paths []string) ([]input, []string) {
	inputs := make([]input, len(paths))
	var violations []string

	for i, path := range paths {
		inputs[i].path = path
		if !filepath.IsAbs(path) {
			violations = append(violations, fmt.Sprintf("%s: path must be absolute", path))
			continue
		}
		info, err := os.Stat(path)
		if err != nil {
			violations = append(violations, fmt.Sprintf("%s: %v", path, err))
			continue
		}
		if !info.Mode().IsRegular() {
			violations = append(violations, fmt.Sprintf("%s: not a regular file", path))
			continue
		}
		data, err := os.ReadFile(path)
		if err != nil {
			violations = append(violations, fmt.Sprintf("%s: cannot read: %v", path, err))
			continue
		}
		inputs[i].data = data
		inputs[i].ok = true
	}
	return inputs, violations
}

func checkPin(path string, data []byte) []string {
	var violations []string

	var object map[string]interface{}
	if err := json.Unmarshal(data, &object); err != nil {
		return []string{fmt.Sprintf("%s: invalid JSON object: %v", path, err)}
	}
	if object == nil {
		return []string{fmt.Sprintf("%s: top-level JSON value must be an object", path)}
	}

	fields := make(map[string]string)
	for _, field := range []string{"name", "version", "upstream", "sha256", "owner_repo"} {
		raw, present := object[field]
		if !present {
			violations = append(violations, fmt.Sprintf("%s: missing required field %q", path, field))
			continue
		}
		value, isString := raw.(string)
		if !isString {
			violations = append(violations, fmt.Sprintf("%s: field %q must be a string", path, field))
			continue
		}
		if value == "" {
			violations = append(violations, fmt.Sprintf("%s: field %q must not be empty", path, field))
			continue
		}
		fields[field] = value
	}

	if name, ok := fields["name"]; ok && !namePattern.MatchString(name) {
		violations = append(violations, fmt.Sprintf("%s: name %q must match %s", path, name, namePattern))
	}
	if ownerRepo, ok := fields["owner_repo"]; ok {
		if violation := validateOwnerRepo(ownerRepo); violation != "" {
			violations = append(violations, fmt.Sprintf("%s: owner_repo %q %s", path, ownerRepo, violation))
		}
	}
	if sha256, ok := fields["sha256"]; ok && !sha256Pattern.MatchString(sha256) {
		violations = append(violations, fmt.Sprintf("%s: sha256 %q must be 64 lowercase hexadecimal characters", path, sha256))
	}
	if upstream, ok := fields["upstream"]; ok {
		if violation := validateUpstream(path, upstream); violation != "" {
			violations = append(violations, violation)
		}
	}
	return violations
}

func validateUpstream(path, upstream string) string {
	if strings.IndexFunc(upstream, unicode.IsSpace) >= 0 {
		return fmt.Sprintf("%s: upstream %q must not contain whitespace", path, upstream)
	}
	parsed, err := url.Parse(upstream)
	if err != nil {
		return fmt.Sprintf("%s: upstream %q is not a valid URL: %v", path, upstream, err)
	}
	if !strings.EqualFold(parsed.Scheme, "https") {
		return fmt.Sprintf("%s: upstream %q must use the https scheme", path, upstream)
	}
	if parsed.Host == "" || parsed.Hostname() == "" {
		return fmt.Sprintf("%s: upstream %q must have a non-empty host", path, upstream)
	}
	if !parsed.IsAbs() {
		return fmt.Sprintf("%s: upstream %q must be an absolute URL", path, upstream)
	}
	return ""
}

func validateOwnerRepo(value string) string {
	parts := strings.Split(value, "/")
	if len(parts) != 2 {
		return "must be two slash-separated components (owner/repo)"
	}
	for _, part := range parts {
		if part == "" {
			return "must not contain empty components"
		}
		if part == "." || part == ".." {
			return "must not use \".\" or \"..\" as a component"
		}
		if !ownerRepoComponentPattern.MatchString(part) {
			return "components must start and end with an alphanumeric character and contain only alphanumerics, '.', '_', '-'"
		}
	}
	return ""
}

func checkOverlay(path string, data []byte) []string {
	var violations []string

	base := filepath.Base(path)
	if !strings.HasPrefix(base, "BUILD.") || base == "BUILD.bazel" {
		violations = append(violations, fmt.Sprintf("%s: overlay basename must start with \"BUILD.\" and must not be \"BUILD.bazel\"", path))
	}
	if len(data) == 0 {
		return append(violations, fmt.Sprintf("%s: file must not be empty", path))
	}

	content := string(data)
	code := sanitize(content, blankAllStrings)
	literalCode := sanitize(content, blankTripleStrings)
	withStrings := sanitize(content, keepStrings)

	packageCalls := findCalls(code, "package")
	if len(packageCalls) > 1 {
		violations = append(violations, fmt.Sprintf("%s: duplicate package(...) declaration", path))
	}

	packagePublic := false
	for _, call := range packageCalls {
		body := literalCode[call.open+1 : call.close]
		for _, list := range namedLists(body, "default_visibility") {
			if listHasPublic(list) {
				packagePublic = true
			}
		}
	}

	targetPublic := false
	for _, call := range ruleCalls(code) {
		body := literalCode[call.open+1 : call.close]
		for _, list := range namedLists(body, "visibility") {
			if listHasPublic(list) {
				targetPublic = true
			}
		}
	}

	if !packagePublic && !targetPublic {
		violations = append(violations, fmt.Sprintf("%s: missing public visibility (package default_visibility or a rule visibility must include %q)", path, "//visibility:public"))
	}

	for _, token := range templateTokens(withStrings) {
		if token != "{{version}}" && token != "{{version_patch}}" {
			violations = append(violations, fmt.Sprintf("%s: unresolved template token %s", path, token))
		}
	}

	if len(ruleCalls(code)) == 0 {
		violations = append(violations, fmt.Sprintf("%s: missing a Bazel rule/macro invocation", path))
	}
	return violations
}

func checkProject(path string, data []byte, required []string) []string {
	var violations []string

	if filepath.Base(path) != "BUILD.bazel" {
		violations = append(violations, fmt.Sprintf("%s: project BUILD basename must be exactly \"BUILD.bazel\"", path))
	}
	if len(data) == 0 {
		return append(violations, fmt.Sprintf("%s: file must not be empty", path))
	}

	content := string(data)
	code := sanitize(content, blankAllStrings)
	calls := findCalls(code, "exports_files")
	if len(calls) == 0 {
		return append(violations, fmt.Sprintf("%s: missing exports_files(...) call", path))
	}

	var all, direct, globPatterns []string
	for _, call := range calls {
		callAll, callDirect, callGlobs := parseExportsCall(content[call.open+1 : call.close])
		all = append(all, callAll...)
		direct = append(direct, callDirect...)
		globPatterns = append(globPatterns, callGlobs...)
	}

	directory := filepath.Dir(path)
	exported := make(map[string]bool)
	for _, name := range all {
		exported[exportBase(name)] = true
	}
	for _, pattern := range globPatterns {
		matches, err := filepath.Glob(filepath.Join(directory, pattern))
		if err != nil {
			continue
		}
		for _, match := range matches {
			exported[filepath.Base(match)] = true
		}
	}
	for _, name := range required {
		if !exported[name] {
			violations = append(violations, fmt.Sprintf("%s: exports_files does not export required file %q", path, name))
		}
	}

	checked := make(map[string]bool)
	for _, name := range direct {
		if !isLiteralFilename(name) || checked[name] {
			continue
		}
		checked[name] = true

		target := filepath.Join(directory, name)
		info, err := os.Stat(target)
		if err != nil {
			violations = append(violations, fmt.Sprintf("%s: exports_files entry %q does not exist next to the BUILD file", path, name))
			continue
		}
		if info.IsDir() {
			continue
		}
	}
	return violations
}

// exportBase strips a Bazel label or package prefix, leaving the file basename.
func exportBase(name string) string {
	if i := strings.LastIndex(name, ":"); i >= 0 {
		name = name[i+1:]
	}
	if i := strings.LastIndex(name, "/"); i >= 0 {
		name = name[i+1:]
	}
	return name
}

func isLiteralFilename(name string) bool {
	if name == "" {
		return false
	}
	// Labels, globs, and explicit subdirectories are not single files to stat.
	if strings.HasPrefix(name, "//") || strings.HasPrefix(name, "@") || strings.HasPrefix(name, ":") {
		return false
	}
	if strings.ContainsAny(name, "*?[{") || strings.HasSuffix(name, "/") {
		return false
	}
	return true
}

func checkExtension(path string, data []byte, pinBase, overlayBase string) []string {
	var violations []string

	if len(data) == 0 {
		return []string{fmt.Sprintf("%s: file must not be empty", path)}
	}

	content := string(data)
	code := sanitize(content, blankAllStrings)
	literalCode := sanitize(content, blankTripleStrings)

	if len(findCalls(code, "module_extension")) == 0 {
		violations = append(violations, fmt.Sprintf("%s: missing module_extension(...) call", path))
	}
	if len(findCalls(code, "repository_rule")) == 0 {
		violations = append(violations, fmt.Sprintf("%s: missing repository_rule(...) declaration", path))
	}
	if !downloadExtractPattern.MatchString(code) {
		violations = append(violations, fmt.Sprintf("%s: missing ctx.download_and_extract(...) call", path))
	}
	if !jsonDecodePattern.MatchString(code) {
		violations = append(violations, fmt.Sprintf("%s: missing json.decode(...) call", path))
	}
	if !ctxReadPattern.MatchString(code) {
		violations = append(violations, fmt.Sprintf("%s: missing ctx.read(...) call", path))
	}
	if !installsBuildFile(code, literalCode) {
		violations = append(violations, fmt.Sprintf("%s: must install the overlay with ctx.file(\"BUILD.bazel\", ...)", path))
	}

	quoted := extensionLiterals(content)
	if !referencesBasename(quoted, pinBase) {
		violations = append(violations, fmt.Sprintf("%s: does not reference pin basename %q as a quoted string literal", path, pinBase))
	}
	if !referencesBasename(quoted, overlayBase) {
		violations = append(violations, fmt.Sprintf("%s: does not reference overlay basename %q as a quoted string literal", path, overlayBase))
	}
	return violations
}

// extensionLiterals returns quoted string literals that can legitimately
// reference a file, excluding triple-quoted docstrings and the arguments of
// fail(...)/print(...) diagnostics.
func extensionLiterals(content string) []string {
	code := sanitize(content, blankAllStrings)
	literal := []byte(sanitize(content, blankTripleStrings))
	for _, name := range []string{"fail", "print"} {
		for _, call := range findCalls(code, name) {
			for i := call.open; i <= call.close && i < len(literal); i++ {
				if literal[i] != '\n' {
					literal[i] = ' '
				}
			}
		}
	}
	return quotedLiterals(string(literal))
}

func installsBuildFile(code, literalCode string) bool {
	for _, match := range ctxFilePattern.FindAllStringIndex(code, -1) {
		open := match[1] - 1
		close, ok := matchParen(code, open)
		if !ok || close <= open {
			continue
		}
		if firstArgumentIsBuildFile(literalCode[open+1 : close]) {
			return true
		}
	}
	return false
}

// firstArgumentIsBuildFile reports whether the first argument is the literal
// "BUILD.bazel", either positionally or as the named path argument.
func firstArgumentIsBuildFile(body string) bool {
	i := 0
	for i < len(body) && isSpace(body[i]) {
		i++
	}
	if i >= len(body) {
		return false
	}
	if isIdentStart(body[i]) {
		start := i
		for i < len(body) && isIdentPart(body[i]) {
			i++
		}
		name := body[start:i]
		j := i
		for j < len(body) && isSpace(body[j]) {
			j++
		}
		if j >= len(body) || body[j] != '=' {
			return false
		}
		if name != "path" {
			return false
		}
		i = j + 1
		for i < len(body) && isSpace(body[i]) {
			i++
		}
		return readLiteralAt(body, i) == "BUILD.bazel"
	}
	return readLiteralAt(body, i) == "BUILD.bazel"
}

func readLiteralAt(s string, start int) string {
	if start < 0 || start >= len(s) || (s[start] != '"' && s[start] != '\'') {
		return ""
	}
	literal, _ := readQuoted(s, start)
	return literal
}

func referencesBasename(literals []string, base string) bool {
	for _, literal := range literals {
		if literal == base ||
			strings.HasSuffix(literal, "/"+base) ||
			strings.HasSuffix(literal, ":"+base) {
			return true
		}
	}
	return false
}

// templateTokens returns every {{...}} token in s, including an unterminated
// token that reaches the end of the file.
func templateTokens(s string) []string {
	var tokens []string
	for i := 0; i < len(s); {
		start := strings.Index(s[i:], "{{")
		if start < 0 {
			break
		}
		start += i
		end := strings.Index(s[start+2:], "}}")
		if end < 0 {
			tokens = append(tokens, s[start:])
			break
		}
		end += start + 4
		tokens = append(tokens, s[start:end])
		i = end
	}
	return tokens
}

type span struct {
	open  int
	close int
}

func findCalls(code, name string) []span {
	var calls []span
	for i := 0; i < len(code); {
		if !isIdentStart(code[i]) {
			i++
			continue
		}
		start := i
		for i < len(code) && isIdentPart(code[i]) {
			i++
		}
		if code[start:i] != name {
			continue
		}
		j := i
		for j < len(code) && isSpace(code[j]) {
			j++
		}
		if j >= len(code) || code[j] != '(' {
			continue
		}
		close, ok := matchParen(code, j)
		if !ok {
			continue
		}
		calls = append(calls, span{open: j, close: close})
		i = close + 1
	}
	return calls
}

func matchParen(code string, open int) (int, bool) {
	depth := 0
	for i := open; i < len(code); i++ {
		switch code[i] {
		case '(':
			depth++
		case ')':
			depth--
			if depth == 0 {
				return i, true
			}
		}
	}
	return 0, false
}

// ruleCalls returns the spans of rule/macro invocations: identifiers followed
// by "(" that are not known non-rule helpers or field accesses.
func ruleCalls(code string) []span {
	var calls []span
	for i := 0; i < len(code); {
		if !isIdentStart(code[i]) {
			i++
			continue
		}
		start := i
		for i < len(code) && isIdentPart(code[i]) {
			i++
		}
		name := code[start:i]
		j := i
		for j < len(code) && isSpace(code[j]) {
			j++
		}
		if j >= len(code) || code[j] != '(' {
			continue
		}
		k := start - 1
		for k >= 0 && isSpace(code[k]) {
			k--
		}
		if k >= 0 && code[k] == '.' {
			continue
		}
		if nonRuleHelpers[name] {
			continue
		}
		close, ok := matchParen(code, j)
		if !ok {
			continue
		}
		calls = append(calls, span{open: j, close: close})
		i = close + 1
	}
	return calls
}

func matchSquare(s string, open int) (int, bool) {
	depth := 0
	for i := open; i < len(s); i++ {
		switch s[i] {
		case '"', '\'':
			i = skipString(s, i) - 1
		case '[':
			depth++
		case ']':
			depth--
			if depth == 0 {
				return i, true
			}
		}
	}
	return 0, false
}

// namedLists returns the bracketed list bodies assigned to name inside body.
func namedLists(body, name string) []string {
	var lists []string
	for i := 0; i < len(body); {
		if isTripleQuoteStart(body, i) {
			i = skipString(body, i)
			continue
		}
		if body[i] == '"' || body[i] == '\'' {
			i = skipString(body, i)
			continue
		}
		if !isIdentStart(body[i]) {
			i++
			continue
		}
		start := i
		for i < len(body) && isIdentPart(body[i]) {
			i++
		}
		if body[start:i] != name {
			continue
		}
		j := i
		for j < len(body) && isSpace(body[j]) {
			j++
		}
		if j >= len(body) || body[j] != '=' {
			continue
		}
		j++
		for j < len(body) && isSpace(body[j]) {
			j++
		}
		if j >= len(body) || body[j] != '[' {
			continue
		}
		close, ok := matchSquare(body, j)
		if !ok {
			continue
		}
		lists = append(lists, body[j+1:close])
		i = close + 1
	}
	return lists
}

func listHasPublic(list string) bool {
	for _, literal := range quotedLiterals(list) {
		if literal == "//visibility:public" {
			return true
		}
	}
	return false
}

func firstListLiterals(args string) []string {
	i := 0
	for i < len(args) && isSpace(args[i]) {
		i++
	}
	if i < len(args) && args[i] == '[' {
		close, ok := matchSquare(args, i)
		if ok {
			return quotedLiterals(args[i+1 : close])
		}
	}
	return nil
}

func parseExportsCall(body string) (all, direct, globs []string) {
	paren, square, brace := 0, 0, 0
	skipValue := false

	for i := 0; i < len(body); {
		c := body[i]

		if c == '#' {
			for i < len(body) && body[i] != '\n' {
				i++
			}
			continue
		}
		if isTripleQuoteStart(body, i) {
			i = skipString(body, i)
			continue
		}
		if c == '"' {
			literal, next := readDoubleQuoted(body, i)
			all = append(all, literal)
			if paren == 0 && !skipValue {
				direct = append(direct, literal)
			}
			i = next
			continue
		}
		if c == '\'' {
			i = skipString(body, i)
			continue
		}
		if isIdentStart(c) {
			start := i
			for i < len(body) && isIdentPart(body[i]) {
				i++
			}
			name := body[start:i]
			j := i
			for j < len(body) && isSpace(body[j]) {
				j++
			}
			if name == "glob" && j < len(body) && body[j] == '(' {
				globs = append(globs, firstListLiterals(body[j+1:])...)
			}
			if paren == 0 && j < len(body) && body[j] == '=' {
				skipValue = true
				i = j + 1
			}
			continue
		}

		switch c {
		case '(':
			paren++
		case ')':
			if paren > 0 {
				paren--
			}
		case '[':
			square++
		case ']':
			if square > 0 {
				square--
			}
		case '{':
			brace++
		case '}':
			if brace > 0 {
				brace--
			}
		case ',':
			if paren == 0 && square == 0 && brace == 0 {
				skipValue = false
			}
		}
		i++
	}
	return all, direct, globs
}

func quotedLiterals(s string) []string {
	var literals []string
	for i := 0; i < len(s); {
		switch s[i] {
		case '#':
			for i < len(s) && s[i] != '\n' {
				i++
			}
		case '"', '\'':
			literal, next := readQuoted(s, i)
			literals = append(literals, literal)
			i = next
		default:
			i++
		}
	}
	return literals
}

func readDoubleQuoted(s string, start int) (string, int) {
	return readQuoted(s, start)
}

func readQuoted(s string, start int) (string, int) {
	quote := s[start]
	var b strings.Builder
	for i := start + 1; i < len(s); {
		switch s[i] {
		case '\\':
			if i+1 < len(s) {
				b.WriteByte(s[i])
				b.WriteByte(s[i+1])
				i += 2
				continue
			}
			b.WriteByte(s[i])
			i++
		case quote:
			return b.String(), i + 1
		default:
			b.WriteByte(s[i])
			i++
		}
	}
	return b.String(), len(s)
}

func skipString(s string, start int) int {
	quote := s[start]
	if isTripleQuoteStart(s, start) {
		for i := start + 3; i+2 < len(s); i++ {
			if s[i] == quote && s[i+1] == quote && s[i+2] == quote {
				return i + 3
			}
		}
		return len(s)
	}
	for i := start + 1; i < len(s); i++ {
		if s[i] == '\\' {
			i++
			continue
		}
		if s[i] == quote {
			return i + 1
		}
	}
	return len(s)
}

func isTripleQuoteStart(s string, i int) bool {
	return i+2 < len(s) && (s[i] == '"' || s[i] == '\'') && s[i+1] == s[i] && s[i+2] == s[i]
}

type stringMode int

const (
	keepStrings stringMode = iota
	blankAllStrings
	blankTripleStrings
)

// sanitize removes comments and, depending on mode, string contents while
// preserving byte offsets and newlines. This lets structural scans operate on
// code without being fooled by parentheses or keywords inside literals.
func sanitize(content string, mode stringMode) string {
	var b strings.Builder
	b.Grow(len(content))

	for i := 0; i < len(content); {
		c := content[i]

		if c == '#' {
			for i < len(content) && content[i] != '\n' {
				b.WriteByte(' ')
				i++
			}
			continue
		}
		if isTripleQuoteStart(content, i) {
			end := skipString(content, i)
			if mode == keepStrings {
				b.WriteString(content[i:end])
			} else {
				writeBlanks(&b, content[i:end])
			}
			i = end
			continue
		}
		if c == '"' || c == '\'' {
			end := skipString(content, i)
			if mode == blankAllStrings {
				writeBlanks(&b, content[i:end])
			} else {
				b.WriteString(content[i:end])
			}
			i = end
			continue
		}
		b.WriteByte(c)
		i++
	}
	return b.String()
}

func writeBlanks(b *strings.Builder, s string) {
	for i := 0; i < len(s); i++ {
		if s[i] == '\n' {
			b.WriteByte('\n')
		} else {
			b.WriteByte(' ')
		}
	}
}

func isIdentStart(c byte) bool {
	return c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
}

func isIdentPart(c byte) bool {
	return isIdentStart(c) || (c >= '0' && c <= '9')
}

func isSpace(c byte) bool {
	return c == ' ' || c == '\t' || c == '\n' || c == '\r'
}
