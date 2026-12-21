package main

import (
	"bytes"
	"encoding/binary"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func writeSyntheticELF(t *testing.T, filePath string, machine uint16, class, data byte) {
	t.Helper()
	header := make([]byte, 64)
	header[0] = 0x7f
	header[1] = 'E'
	header[2] = 'L'
	header[3] = 'F'
	header[4] = class
	header[5] = data
	header[6] = 1
	binary.LittleEndian.PutUint16(header[16:18], 2)
	binary.LittleEndian.PutUint16(header[18:20], machine)
	if err := os.MkdirAll(filepath.Dir(filePath), 0o755); err != nil {
		t.Fatalf("mkdir: %v", err)
	}
	if err := os.WriteFile(filePath, header, 0o755); err != nil {
		t.Fatalf("write ELF: %v", err)
	}
}

func writePackageJSONWithPlatform(t *testing.T, filePath, name, version string) {
	t.Helper()
	content := "{\"name\":\"" + name + "\",\"version\":\"" + version + "\",\"os\":[\"linux\"],\"cpu\":[\"arm64\"]}\n"
	writeTestFile(t, filePath, content, 0o644)
}

func TestVerifyELFChecksFormat(t *testing.T) {
	root := t.TempDir()
	valid := filepath.Join(root, "valid")
	writeSyntheticELF(t, valid, 183, 2, 1)
	if err := verifyELF(valid); err != nil {
		t.Fatalf("valid ELF rejected: %v", err)
	}
	wrongMachine := filepath.Join(root, "x64")
	writeSyntheticELF(t, wrongMachine, 62, 2, 1)
	if err := verifyELF(wrongMachine); err == nil || !strings.Contains(err.Error(), "expected aarch64") {
		t.Fatalf("unexpected x64 error: %v", err)
	}
	wrongClass := filepath.Join(root, "class32")
	writeSyntheticELF(t, wrongClass, 183, 1, 1)
	if err := verifyELF(wrongClass); err == nil || !strings.Contains(err.Error(), "not a 64-bit ELF") {
		t.Fatalf("unexpected class error: %v", err)
	}
	wrongData := filepath.Join(root, "bigendian")
	writeSyntheticELF(t, wrongData, 183, 2, 2)
	if err := verifyELF(wrongData); err == nil || !strings.Contains(err.Error(), "not a little-endian ELF") {
		t.Fatalf("unexpected endian error: %v", err)
	}
	notELF := filepath.Join(root, "text")
	writeTestFile(t, notELF, strings.Repeat("x", 128), 0o644)
	if err := verifyELF(notELF); err == nil || !strings.Contains(err.Error(), "is not an ELF file") {
		t.Fatalf("unexpected non-ELF error: %v", err)
	}
}

func TestSmokeVerifiesVersionAndBunMode(t *testing.T) {
	root := t.TempDir()
	binary := filepath.Join(root, "opencode")
	writeSyntheticELF(t, binary, 183, 2, 1)
	report := filepath.Join(root, "report", "smoke.txt")
	commands := []Command{}
	run := func(command Command) (CommandOutput, error) {
		commands = append(commands, command)
		env := environmentMap(command.Env)
		if env["HOME"] != "/nonexistent" || env["PATH"] != "/nonexistent" {
			return CommandOutput{}, errors.New("smoke env not sanitized")
		}
		if len(command.Args) != 1 || command.Args[0] != "--version" {
			return CommandOutput{}, errors.New("unexpected smoke args")
		}
		if _, ok := env["BUN_BE_BUN"]; ok {
			return CommandOutput{Stdout: []byte("1.4.4\n")}, nil
		}
		return CommandOutput{Stdout: []byte("opencode v2.6.6\n")}, nil
	}
	err := Smoke(SmokeOptions{
		BinaryPath:       binary,
		ExpectVersion:    "2.6.6",
		ExpectBunVersion: "1.4.4",
		ReportPath:       report,
		Run:              run,
	})
	if err != nil {
		t.Fatalf("Smoke: %v", err)
	}
	if len(commands) != 2 {
		t.Fatalf("commands = %d, expected 2", len(commands))
	}
	firstEnv := environmentMap(commands[0].Env)
	secondEnv := environmentMap(commands[1].Env)
	if _, ok := firstEnv["BUN_BE_BUN"]; ok {
		t.Fatalf("first invocation must not set BUN_BE_BUN: %v", firstEnv)
	}
	if secondEnv["BUN_BE_BUN"] != "1" {
		t.Fatalf("second invocation must set BUN_BE_BUN=1: %v", secondEnv)
	}
	data, err := os.ReadFile(report)
	if err != nil {
		t.Fatalf("read report: %v", err)
	}
	content := string(data)
	for _, expected := range []string{
		"format=ELF64LE\n",
		"arch=aarch64\n",
		"version=opencode v2.6.6\n",
		"bun_be_bun=1.4.4\n",
		"sha256=",
	} {
		if !strings.Contains(content, expected) {
			t.Fatalf("report %q missing %q", content, expected)
		}
	}
}

func TestSmokeRejectsWrongVersionOutput(t *testing.T) {
	root := t.TempDir()
	binary := filepath.Join(root, "opencode")
	writeSyntheticELF(t, binary, 183, 2, 1)
	run := func(command Command) (CommandOutput, error) {
		return CommandOutput{Stdout: []byte("opencode v2.6.5\n")}, nil
	}
	err := Smoke(SmokeOptions{
		BinaryPath:       binary,
		ExpectVersion:    "2.6.6",
		ExpectBunVersion: "1.4.4",
		ReportPath:       filepath.Join(root, "report.txt"),
		Run:              run,
	})
	if err == nil || !strings.Contains(err.Error(), "opencode --version printed") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestSmokeRejectsWrongBunBeBunOutput(t *testing.T) {
	root := t.TempDir()
	binary := filepath.Join(root, "opencode")
	writeSyntheticELF(t, binary, 183, 2, 1)
	run := func(command Command) (CommandOutput, error) {
		env := environmentMap(command.Env)
		if _, ok := env["BUN_BE_BUN"]; ok {
			return CommandOutput{Stdout: []byte("1.4.3\n")}, nil
		}
		return CommandOutput{Stdout: []byte("opencode v2.6.6\n")}, nil
	}
	err := Smoke(SmokeOptions{
		BinaryPath:       binary,
		ExpectVersion:    "2.6.6",
		ExpectBunVersion: "1.4.4",
		ReportPath:       filepath.Join(root, "report.txt"),
		Run:              run,
	})
	if err == nil || !strings.Contains(err.Error(), "BUN_BE_BUN=1 opencode --version printed") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestSmokeRejectsNonzeroExit(t *testing.T) {
	root := t.TempDir()
	binary := filepath.Join(root, "opencode")
	writeSyntheticELF(t, binary, 183, 2, 1)
	run := func(command Command) (CommandOutput, error) {
		return CommandOutput{Stderr: []byte("simulated crash\n")}, errors.New("exit status 1")
	}
	err := Smoke(SmokeOptions{
		BinaryPath:       binary,
		ExpectVersion:    "2.6.6",
		ExpectBunVersion: "1.4.4",
		ReportPath:       filepath.Join(root, "report.txt"),
		Run:              run,
	})
	if err == nil || !strings.Contains(err.Error(), "run opencode --version") || !strings.Contains(err.Error(), "simulated crash") {
		t.Fatalf("unexpected error: %v", err)
	}
}

func TestSmokeRejectsInvalidOptions(t *testing.T) {
	var stdout, stderr bytes.Buffer
	if code := run([]string{"smoke"}, &stdout, &stderr); code != 1 {
		t.Fatalf("run smoke without flags = %d, expected 1", code)
	}
	if !strings.Contains(stderr.String(), "binary path is required") {
		t.Fatalf("unexpected stderr: %s", stderr.String())
	}
}
