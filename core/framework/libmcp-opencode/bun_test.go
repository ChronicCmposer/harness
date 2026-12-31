package main

import (
	"path/filepath"
	"testing"
)

func TestPluginBunModules(t *testing.T) {
	args := positionalArgs()
	if len(args) < 2 {
		t.Fatalf("expected bun binary and test files, got %v", args)
	}
	bun := resolveInput(t, args[0])
	for _, raw := range args[1:] {
		testFile := resolveInput(t, raw)
		t.Run(filepath.Base(testFile), func(t *testing.T) {
			cmd := bunTestCommand(bun, "test", testFile)
			out, err := cmd.CombinedOutput()
			if err != nil {
				t.Fatalf("bun test %s failed: %v\n%s", testFile, err, out)
			}
			t.Log(string(out))
		})
	}
}
