// Command busybox_usage packages the NUL-separated output of BusyBox's host
// "usage" generator into include/usage_compressed.h, or verifies an existing
// header against that stream.
//
// Generate (requires bzip2 on PATH, or -bzip2):
//
//	busybox_usage -usage-bin ./usage -applets applets.txt -out usage_compressed.h
//
// Check (stdlib only; no bzip2 dependency):
//
//	busybox_usage -check -header usage_compressed.h -usage-bin ./usage
package main

import (
	"bufio"
	"bytes"
	"compress/bzip2"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
)

const (
	bytesPerLine = 16
	fileMode     = 0o644
)

type options struct {
	check       bool
	usagePath   string
	usageBin    string
	outPath     string
	headerPath  string
	appletsPath string
	bzip2Path   string
}

func main() {
	if err := run(os.Args[1:], os.Stderr); err != nil {
		fmt.Fprintln(os.Stderr, "busybox_usage:", err)
		os.Exit(1)
	}
}

func run(args []string, stderr io.Writer) error {
	opts, err := parseFlags(args, stderr)
	if err != nil {
		return err
	}
	raw, err := loadUsage(opts)
	if err != nil {
		return err
	}
	if opts.appletsPath != "" {
		if err := validateAppletCount(opts.appletsPath, raw); err != nil {
			return err
		}
	}
	if opts.check {
		if opts.headerPath == "" {
			return errors.New("-check requires -header")
		}
		return checkHeader(opts.headerPath, raw)
	}
	if opts.outPath == "" {
		return errors.New("generate mode requires -out")
	}
	packed, err := packBzip2(raw, opts.bzip2Path)
	if err != nil {
		return err
	}
	if err := verifyPacked(packed, raw); err != nil {
		return err
	}
	return writeFileAtomic(opts.outPath, []byte(renderHeader(raw, packed)))
}

func parseFlags(args []string, stderr io.Writer) (options, error) {
	var opts options
	flags := flag.NewFlagSet("busybox_usage", flag.ContinueOnError)
	flags.SetOutput(stderr)
	flags.BoolVar(&opts.check, "check", false, "verify an existing header instead of writing one")
	flags.StringVar(&opts.usagePath, "usage", "", "file containing the raw NUL-separated usage stream")
	flags.StringVar(&opts.usageBin, "usage-bin", "", "executable that writes the raw NUL-separated usage stream")
	flags.StringVar(&opts.outPath, "out", "", "header path to write in generate mode")
	flags.StringVar(&opts.headerPath, "header", "", "header path to verify in check mode")
	flags.StringVar(&opts.appletsPath, "applets", "", "optional newline-separated applet names for count/order checks")
	flags.StringVar(&opts.bzip2Path, "bzip2", "bzip2", "bzip2 executable used in generate mode")
	if err := flags.Parse(args); err != nil {
		return opts, err
	}
	if flags.NArg() != 0 {
		return opts, fmt.Errorf("unexpected arguments: %v", flags.Args())
	}
	return opts, validateOptions(opts)
}

func validateOptions(opts options) error {
	if opts.usagePath != "" && opts.usageBin != "" {
		return errors.New("use only one of -usage and -usage-bin")
	}
	if opts.usagePath == "" && opts.usageBin == "" {
		return errors.New("one of -usage or -usage-bin is required")
	}
	return nil
}

func loadUsage(opts options) ([]byte, error) {
	if opts.usagePath != "" {
		raw, err := os.ReadFile(opts.usagePath)
		if err != nil {
			return nil, fmt.Errorf("read usage stream: %w", err)
		}
		return validateUsageStream(raw)
	}
	command := exec.Command(opts.usageBin)
	var stdout, stderr bytes.Buffer
	command.Stdout = &stdout
	command.Stderr = &stderr
	if err := command.Run(); err != nil {
		return nil, fmt.Errorf("run %s: %w: %s", opts.usageBin, err, strings.TrimSpace(stderr.String()))
	}
	return validateUsageStream(stdout.Bytes())
}

func validateUsageStream(raw []byte) ([]byte, error) {
	if len(raw) == 0 {
		return nil, errors.New("usage stream is empty")
	}
	if raw[len(raw)-1] != 0 {
		return nil, errors.New("usage stream must end with NUL")
	}
	return raw, nil
}

func validateAppletCount(path string, raw []byte) error {
	names, err := readAppletNames(path)
	if err != nil {
		return err
	}
	if !sort.StringsAreSorted(names) {
		return fmt.Errorf("%s: applet names are not sorted", path)
	}
	count := bytes.Count(raw, []byte{0})
	if count != len(names) {
		return fmt.Errorf("%s: %d applet names but usage stream has %d messages", path, len(names), count)
	}
	return nil
}

func readAppletNames(path string) ([]string, error) {
	file, err := os.Open(path)
	if err != nil {
		return nil, fmt.Errorf("read applet names: %w", err)
	}
	defer file.Close()

	var names []string
	scanner := bufio.NewScanner(file)
	for scanner.Scan() {
		name := strings.TrimSuffix(scanner.Text(), "\r")
		if name == "" {
			continue
		}
		names = append(names, name)
	}
	if err := scanner.Err(); err != nil {
		return nil, fmt.Errorf("read applet names: %w", err)
	}
	if len(names) == 0 {
		return nil, fmt.Errorf("%s: no applet names", path)
	}
	return names, nil
}

func packBzip2(raw []byte, bzip2Path string) ([]byte, error) {
	if bzip2Path == "" {
		bzip2Path = "bzip2"
	}
	command := exec.Command(bzip2Path, "-1")
	command.Stdin = bytes.NewReader(raw)
	var stdout, stderr bytes.Buffer
	command.Stdout = &stdout
	command.Stderr = &stderr
	if err := command.Run(); err != nil {
		return nil, fmt.Errorf("%s -1: %w: %s", bzip2Path, err, strings.TrimSpace(stderr.String()))
	}
	packed := stdout.Bytes()
	if len(packed) < 2 || packed[0] != 'B' || packed[1] != 'Z' {
		return nil, errors.New("bzip2 output does not start with BZ")
	}
	// BusyBox stores the stream without its two-byte BZ prefix; the runtime
	// reconstructs it before calling the decompressor.
	return append([]byte(nil), packed[2:]...), nil
}

func decompressPacked(packed []byte) ([]byte, error) {
	full := packed
	if len(packed) < 2 || packed[0] != 'B' || packed[1] != 'Z' {
		full = append([]byte{'B', 'Z'}, packed...)
	}
	raw, err := io.ReadAll(bzip2.NewReader(bytes.NewReader(full)))
	if err != nil {
		return nil, fmt.Errorf("decompress bzip2: %w", err)
	}
	return raw, nil
}

func verifyPacked(packed, want []byte) error {
	got, err := decompressPacked(packed)
	if err != nil {
		return err
	}
	if !bytes.Equal(got, want) {
		return errors.New("bzip2 round trip does not reproduce the usage stream")
	}
	return nil
}

func renderHeader(raw, packed []byte) string {
	var header strings.Builder
	header.WriteString("#define UNPACKED_USAGE \"\" \\\n")
	writeEscapedLines(&header, raw, func(byteValue byte) string {
		return fmt.Sprintf("\\%03o", byteValue)
	})
	header.WriteString("\n")
	fmt.Fprintf(&header, "#define UNPACKED_USAGE_LENGTH %d\n\n", len(raw))

	header.WriteString("#define PACKED_USAGE \\\n")
	writePackedLines(&header, packed)
	header.WriteString("\n")
	return header.String()
}

func writeEscapedLines(header *strings.Builder, data []byte, render func(byte) string) {
	for start := 0; start < len(data); start += bytesPerLine {
		end := start + bytesPerLine
		if end > len(data) {
			end = len(data)
		}
		header.WriteByte('"')
		for _, byteValue := range data[start:end] {
			header.WriteString(render(byteValue))
		}
		header.WriteString("\" \\\n")
	}
}

func writePackedLines(header *strings.Builder, data []byte) {
	for start := 0; start < len(data); start += bytesPerLine {
		end := start + bytesPerLine
		if end > len(data) {
			end = len(data)
		}
		for index, byteValue := range data[start:end] {
			if index > 0 {
				header.WriteByte(',')
			}
			fmt.Fprintf(header, "0%03o", byteValue)
		}
		header.WriteString(", \\\n")
	}
}

func writeFileAtomic(path string, data []byte) error {
	directory := filepath.Dir(path)
	temporary, err := os.CreateTemp(directory, filepath.Base(path)+".tmp.*")
	if err != nil {
		return fmt.Errorf("create temporary header: %w", err)
	}
	temporaryPath := temporary.Name()
	defer os.Remove(temporaryPath)

	if _, err := temporary.Write(data); err != nil {
		temporary.Close()
		return fmt.Errorf("write temporary header: %w", err)
	}
	if err := temporary.Chmod(fileMode); err != nil {
		temporary.Close()
		return fmt.Errorf("chmod temporary header: %w", err)
	}
	if err := temporary.Close(); err != nil {
		return fmt.Errorf("close temporary header: %w", err)
	}
	if err := os.Rename(temporaryPath, path); err != nil {
		return fmt.Errorf("replace header: %w", err)
	}
	return nil
}

var (
	unpackedLengthPattern = regexp.MustCompile(`(?m)^#define\s+UNPACKED_USAGE_LENGTH\s+(\d+)\s*$`)
	packedTokenPattern    = regexp.MustCompile(`^0[0-7]{3}$`)
)

func checkHeader(path string, raw []byte) error {
	contents, err := os.ReadFile(path)
	if err != nil {
		return fmt.Errorf("read header: %w", err)
	}
	header := string(contents)

	length, err := parseUnpackedLength(header)
	if err != nil {
		return err
	}
	if length != len(raw) {
		return fmt.Errorf("%s: UNPACKED_USAGE_LENGTH is %d, usage stream is %d bytes", path, length, len(raw))
	}

	unpacked, err := parseUnpackedUsage(header)
	if err != nil {
		return err
	}
	if !bytes.Equal(unpacked, raw) {
		return fmt.Errorf("%s: UNPACKED_USAGE does not match the usage stream", path)
	}

	packed, err := parsePackedUsage(header)
	if err != nil {
		return err
	}
	decoded, err := decompressPacked(packed)
	if err != nil {
		return fmt.Errorf("%s: %w", path, err)
	}
	if !bytes.Equal(decoded, raw) {
		return fmt.Errorf("%s: PACKED_USAGE does not decompress to the usage stream", path)
	}
	return nil
}

func parseUnpackedLength(header string) (int, error) {
	match := unpackedLengthPattern.FindStringSubmatch(header)
	if match == nil {
		return 0, errors.New("header is missing UNPACKED_USAGE_LENGTH")
	}
	length, err := strconv.Atoi(match[1])
	if err != nil {
		return 0, fmt.Errorf("parse UNPACKED_USAGE_LENGTH: %w", err)
	}
	return length, nil
}

func parseUnpackedUsage(header string) ([]byte, error) {
	const startMarker = "#define UNPACKED_USAGE"
	const endMarker = "#define UNPACKED_USAGE_LENGTH"
	start := strings.Index(header, startMarker)
	if start < 0 {
		return nil, errors.New("header is missing UNPACKED_USAGE")
	}
	rest := header[start+len(startMarker):]
	end := strings.Index(rest, endMarker)
	if end < 0 {
		return nil, errors.New("header is missing UNPACKED_USAGE_LENGTH after UNPACKED_USAGE")
	}
	section := rest[:end]

	var usage []byte
	for offset := 0; offset < len(section); {
		open := strings.IndexByte(section[offset:], '"')
		if open < 0 {
			break
		}
		offset += open
		close := findClosingQuote(section, offset)
		if close < 0 {
			return nil, errors.New("unterminated UNPACKED_USAGE string")
		}
		value, err := strconv.Unquote(section[offset : close+1])
		if err != nil {
			return nil, fmt.Errorf("decode UNPACKED_USAGE string: %w", err)
		}
		usage = append(usage, value...)
		offset = close + 1
	}
	if len(usage) == 0 {
		return nil, errors.New("UNPACKED_USAGE is empty")
	}
	return usage, nil
}

func findClosingQuote(source string, open int) int {
	for index := open + 1; index < len(source); index++ {
		switch source[index] {
		case '\\':
			index++
		case '"':
			return index
		}
	}
	return -1
}

func parsePackedUsage(header string) ([]byte, error) {
	const marker = "#define PACKED_USAGE"
	start := strings.Index(header, marker)
	if start < 0 {
		return nil, errors.New("header is missing PACKED_USAGE")
	}
	lines := strings.Split(header[start+len(marker):], "\n")
	if len(lines) < 2 {
		return nil, errors.New("PACKED_USAGE is empty")
	}

	var packed []byte
	for _, line := range lines[1:] {
		line = strings.TrimSpace(line)
		if line == "" {
			break
		}
		line = strings.TrimSuffix(strings.TrimSpace(line), "\\")
		for _, token := range strings.Split(line, ",") {
			token = strings.TrimSpace(token)
			if token == "" {
				continue
			}
			if !packedTokenPattern.MatchString(token) {
				return nil, fmt.Errorf("invalid PACKED_USAGE token %q", token)
			}
			value, err := strconv.ParseUint(token[1:], 8, 8)
			if err != nil {
				return nil, fmt.Errorf("parse PACKED_USAGE token %q: %w", token, err)
			}
			packed = append(packed, byte(value))
		}
	}
	if len(packed) == 0 {
		return nil, errors.New("PACKED_USAGE is empty")
	}
	return packed, nil
}
