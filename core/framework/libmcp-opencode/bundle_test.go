package main

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestLibmcpOpencodeBundle(t *testing.T) {
	args := positionalArgs()
	if len(args) != 2 {
		t.Fatalf("expected bun binary and library bundle, got %v", args)
	}
	bun := resolveInput(t, args[0])
	bundlePath := resolveInput(t, args[1])
	bundled, err := os.ReadFile(bundlePath)
	if err != nil {
		t.Fatalf("read bundle: %v", err)
	}
	for _, needle := range [][]byte{
		[]byte("createMcpDiscoveryPlugin"),
		[]byte("ServiceDiscovery"),
		[]byte("resolveMdnsService"),
		[]byte("MCP_PROTOCOL"),
		[]byte("node:dgram"),
		[]byte("2026-07-28"),
	} {
		if !bytes.Contains(bundled, needle) {
			t.Fatalf("bundle missing %q", needle)
		}
	}
	for _, forbidden := range [][]byte{
		[]byte("hue-lights"),
		[]byte("Hue Lights MCP"),
		[]byte("_hue-lights-mcp"),
		[]byte("hue.scheduled_job.finished"),
		[]byte("node_modules"),
		[]byte("export default"),
	} {
		if bytes.Contains(bundled, forbidden) {
			t.Fatalf("bundle unexpectedly contains %q", forbidden)
		}
	}

	script := `import { pathToFileURL } from "node:url";
const mod = await import(pathToFileURL(process.env.BUNDLE_PATH).href);
for (const name of ["createMcpDiscoveryPlugin", "ServiceDiscovery", "resolveMdnsService"]) {
  if (typeof mod[name] !== "function") {
    console.error("missing export " + name);
    process.exit(1);
  }
}
if (Object.hasOwn(mod, "default")) {
  console.error("unexpected default export");
  process.exit(1);
}
console.log(Object.keys(mod).sort().join(","));
`
	scriptPath := filepath.Join(t.TempDir(), "check.mjs")
	if err := os.WriteFile(scriptPath, []byte(script), 0o600); err != nil {
		t.Fatalf("write check script: %v", err)
	}
	cmd := bunTestCommand(bun, scriptPath)
	cmd.Env = append(cmd.Env, "BUNDLE_PATH="+bundlePath)
	out, err := cmd.CombinedOutput()
	if err != nil {
		t.Fatalf("bundle export check failed: %v\n%s", err, out)
	}
	output := string(out)
	for _, name := range []string{
		"createMcpDiscoveryPlugin",
		"MCP_PROTOCOL",
		"ServiceDiscovery",
		"resolveMdnsService",
	} {
		if !strings.Contains(output, name) {
			t.Fatalf("bundle exports missing %q: %s", name, output)
		}
	}
}
