package main

import (
	"path/filepath"
	"testing"
)

func TestPluginBunModules(t *testing.T) {
	args := positionalArgs()
	if len(args) < 3 {
		t.Fatalf("expected git binary, bun binary, and test files, got %v", args)
	}
	gitEnv := hermeticGitEnv(t, args[0])
	bun := resolveInput(t, args[1])
	for _, raw := range args[2:] {
		testFile := resolveInput(t, raw)
		t.Run(filepath.Base(testFile), func(t *testing.T) {
			cmd := bunTestCommand(bun, gitEnv, "test", testFile)
			out, err := cmd.CombinedOutput()
			if err != nil {
				t.Fatalf("bun test %s failed: %v\n%s", testFile, err, out)
			}
			t.Log(string(out))
		})
	}
}
