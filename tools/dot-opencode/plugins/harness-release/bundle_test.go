package main

import (
	"bytes"
	"os"
	"testing"
)

func TestPluginBundleExternals(t *testing.T) {
	args := positionalArgs()
	if len(args) != 1 {
		t.Fatalf("expected plugin bundle, got %v", args)
	}
	bundled, err := os.ReadFile(resolveInput(t, args[0]))
	if err != nil {
		t.Fatalf("read bundle: %v", err)
	}
	for _, needle := range [][]byte{
		[]byte("from \"@opencode/plugin/effect\""),
		[]byte("from \"effect\""),
		[]byte("harness_commit"),
		[]byte("harness_bump_patch"),
		[]byte("harness_release_build"),
		[]byte("harness_release_publish"),
		[]byte("//:libharness_linux_aarch64_musl"),
		[]byte("//:libmcp_linux_aarch64_musl"),
		[]byte("//:libmcp_opencode"),
	} {
		if !bytes.Contains(bundled, needle) {
			t.Fatalf("bundle missing %q", needle)
		}
	}
	if bytes.Contains(bundled, []byte("node_modules/@opencode/plugin")) {
		t.Fatalf("bundle inlined @opencode/plugin")
	}
}
