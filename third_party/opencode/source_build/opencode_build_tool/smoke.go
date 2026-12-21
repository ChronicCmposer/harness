package main

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

func validateSmokeOptions(options SmokeOptions) error {
	if options.BinaryPath == "" {
		return errors.New("binary path is required")
	}
	if options.ExpectVersion == "" {
		return errors.New("expected version is required")
	}
	if options.ExpectBunVersion == "" {
		return errors.New("expected Bun version is required")
	}
	if options.ReportPath == "" {
		return errors.New("report path is required")
	}
	return nil
}

func smokeEnvironment() []string {
	env := []string{
		"HOME=/nonexistent",
		"PATH=/nonexistent",
		"NO_COLOR=1",
		"BUN_DISABLE_TELEMETRY=1",
		"DO_NOT_TRACK=1",
	}
	if tmp := os.Getenv("TMPDIR"); tmp != "" {
		env = append(env, "TMPDIR="+tmp)
	}
	return env
}

func Smoke(options SmokeOptions) error {
	if err := validateSmokeOptions(options); err != nil {
		return err
	}
	binaryPath, err := filepath.Abs(options.BinaryPath)
	if err != nil {
		return err
	}
	reportPath, err := filepath.Abs(options.ReportPath)
	if err != nil {
		return err
	}
	options.BinaryPath = binaryPath
	options.ReportPath = reportPath
	if err := verifyELF(options.BinaryPath); err != nil {
		return fmt.Errorf("source-built binary ELF check: %w", err)
	}
	runner := options.Run
	if runner == nil {
		runner = defaultRunner
	}
	workDir := filepath.Dir(options.BinaryPath)
	baseEnv := smokeEnvironment()
	output, err := runner(Command{
		Path: options.BinaryPath,
		Args: []string{"--version"},
		Dir:  workDir,
		Env:  baseEnv,
	})
	if err != nil {
		return commandError("run opencode --version", err, output)
	}
	expectedVersionOutput := "opencode v" + options.ExpectVersion
	if actual := strings.TrimSpace(string(output.Stdout)); actual != expectedVersionOutput {
		return fmt.Errorf("opencode --version printed %q, expected %q", actual, expectedVersionOutput)
	}
	bunEnv := append(append([]string{}, baseEnv...), "BUN_BE_BUN=1")
	output, err = runner(Command{
		Path: options.BinaryPath,
		Args: []string{"--version"},
		Dir:  workDir,
		Env:  bunEnv,
	})
	if err != nil {
		return commandError("run BUN_BE_BUN=1 opencode --version", err, output)
	}
	if actual := strings.TrimSpace(string(output.Stdout)); actual != options.ExpectBunVersion {
		return fmt.Errorf("BUN_BE_BUN=1 opencode --version printed %q, expected %q", actual, options.ExpectBunVersion)
	}
	digest, err := sha256File(options.BinaryPath)
	if err != nil {
		return fmt.Errorf("hash source-built binary: %w", err)
	}
	report := fmt.Sprintf(
		"format=ELF64LE\narch=aarch64\nversion=%s\nbun_be_bun=%s\nsha256=%s\n",
		expectedVersionOutput,
		options.ExpectBunVersion,
		digest,
	)
	if err := os.MkdirAll(filepath.Dir(options.ReportPath), 0o755); err != nil {
		return fmt.Errorf("create report directory: %w", err)
	}
	if err := os.WriteFile(options.ReportPath, []byte(report), 0o644); err != nil {
		return fmt.Errorf("write smoke report: %w", err)
	}
	return nil
}
