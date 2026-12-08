package main

import (
	"bytes"
	"encoding/hex"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

const (
	testUsage = "hello\x00world\x00"
	// bzip2 -1 of testUsage with the leading "BZ" removed.
	testPackedHex = "6831314159265359a942cccf00000241804000064490802000310c0821a369080723ae878bb9229c284854a1666780"
)

func testPacked(t *testing.T) []byte {
	t.Helper()
	packed, err := hex.DecodeString(strings.TrimSpace(testPackedHex))
	if err != nil {
		t.Fatalf("decode fixture: %v", err)
	}
	return packed
}

func TestRenderAndParseRoundTrip(t *testing.T) {
	raw := []byte(testUsage)
	packed := testPacked(t)

	header := renderHeader(raw, packed)

	length, err := parseUnpackedLength(header)
	if err != nil {
		t.Fatalf("parse length: %v", err)
	}
	if length != len(raw) {
		t.Fatalf("length = %d, want %d", length, len(raw))
	}

	unpacked, err := parseUnpackedUsage(header)
	if err != nil {
		t.Fatalf("parse UNPACKED_USAGE: %v", err)
	}
	if !bytes.Equal(unpacked, raw) {
		t.Fatalf("UNPACKED_USAGE = %q, want %q", unpacked, raw)
	}

	parsedPacked, err := parsePackedUsage(header)
	if err != nil {
		t.Fatalf("parse PACKED_USAGE: %v", err)
	}
	if !bytes.Equal(parsedPacked, packed) {
		t.Fatalf("PACKED_USAGE = %x, want %x", parsedPacked, packed)
	}

	decoded, err := decompressPacked(parsedPacked)
	if err != nil {
		t.Fatalf("decompress PACKED_USAGE: %v", err)
	}
	if !bytes.Equal(decoded, raw) {
		t.Fatalf("decompressed = %q, want %q", decoded, raw)
	}
}

func TestCheckHeader(t *testing.T) {
	raw := []byte(testUsage)
	headerPath := filepath.Join(t.TempDir(), "usage_compressed.h")
	if err := os.WriteFile(headerPath, []byte(renderHeader(raw, testPacked(t))), 0o644); err != nil {
		t.Fatalf("write header: %v", err)
	}
	if err := checkHeader(headerPath, raw); err != nil {
		t.Fatalf("checkHeader: %v", err)
	}

	badLength := strings.Replace(
		string(mustRead(t, headerPath)),
		"#define UNPACKED_USAGE_LENGTH 12",
		"#define UNPACKED_USAGE_LENGTH 11",
		1,
	)
	if err := os.WriteFile(headerPath, []byte(badLength), 0o644); err != nil {
		t.Fatalf("write bad header: %v", err)
	}
	if err := checkHeader(headerPath, raw); err == nil {
		t.Fatal("checkHeader accepted a header with the wrong length")
	}
}

func TestValidateAppletCount(t *testing.T) {
	raw := []byte(testUsage)
	directory := t.TempDir()

	good := filepath.Join(directory, "good.txt")
	if err := os.WriteFile(good, []byte("hello\nworld\n"), 0o644); err != nil {
		t.Fatalf("write names: %v", err)
	}
	if err := validateAppletCount(good, raw); err != nil {
		t.Fatalf("validateAppletCount: %v", err)
	}

	unsorted := filepath.Join(directory, "unsorted.txt")
	if err := os.WriteFile(unsorted, []byte("world\nhello\n"), 0o644); err != nil {
		t.Fatalf("write names: %v", err)
	}
	if err := validateAppletCount(unsorted, raw); err == nil {
		t.Fatal("validateAppletCount accepted unsorted names")
	}

	tooMany := filepath.Join(directory, "too-many.txt")
	if err := os.WriteFile(tooMany, []byte("a\nb\nc\n"), 0o644); err != nil {
		t.Fatalf("write names: %v", err)
	}
	if err := validateAppletCount(tooMany, raw); err == nil {
		t.Fatal("validateAppletCount accepted the wrong count")
	}
}

func TestParsePackedUsageRejectsInvalidToken(t *testing.T) {
	header := "#define PACKED_USAGE \\\n0123,9999, \\\n\n"
	if _, err := parsePackedUsage(header); err == nil {
		t.Fatal("parsePackedUsage accepted an invalid token")
	}
}

func TestPackBzip2(t *testing.T) {
	if _, err := exec.LookPath("bzip2"); err != nil {
		t.Skip("bzip2 is not available")
	}
	raw := []byte(testUsage)
	packed, err := packBzip2(raw, "bzip2")
	if err != nil {
		t.Fatalf("packBzip2: %v", err)
	}
	if err := verifyPacked(packed, raw); err != nil {
		t.Fatalf("verifyPacked: %v", err)
	}
}

func mustRead(t *testing.T, path string) []byte {
	t.Helper()
	contents, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read %s: %v", path, err)
	}
	return contents
}
