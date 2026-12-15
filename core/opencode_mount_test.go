// Mounted-plugin integration test for //core:opencode_image.
//
// The image no longer bakes plugins or deployment config. This test stages the
// real deployment inputs with the real deploy executable into simulated host
// plugin/config directories, composes the image layers, then mounts those host
// directories at /config/opencode/plugins and /config under bubblewrap — the
// same paths a runtime mount uses — and exercises the container against them.
package main

import (
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

var ortRe = regexp.MustCompile(`ORT_OK inputs=input_ids`)

func TestOpencodeMountedPlugins(t *testing.T) {
	var testArgs []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		testArgs = append(testArgs, arg)
	}
	if len(testArgs) != 12 {
		t.Fatalf("expected 12 test inputs (3 image layers, deploy, plugin index, 5 plugin archives, 2 config files), got %d: %v", len(testArgs), testArgs)
	}

	layers := make([]string, 3)
	for i := range layers {
		layers[i] = resolveTestPath(t, testArgs[i])
	}
	deployBin := resolveTestPath(t, testArgs[3])
	pluginsIndex := resolveTestPath(t, testArgs[4])
	archiveInputs := map[string]string{
		"current-time":          resolveTestPath(t, testArgs[5]),
		"direnv":                resolveTestPath(t, testArgs[6]),
		"no-bash-contract":      resolveTestPath(t, testArgs[7]),
		"count-deepseek-tokens": resolveTestPath(t, testArgs[8]),
		"magic-context":         resolveTestPath(t, testArgs[9]),
	}
	direnvToml := resolveTestPath(t, testArgs[10])
	magicContextJsonc := resolveTestPath(t, testArgs[11])

	if _, err := exec.LookPath("bwrap"); err != nil {
		t.Fatalf("opencode_mount_test: required tool `bwrap` (bubblewrap) is not installed: %v", err)
	}

	root := t.TempDir()
	for _, layer := range layers {
		extractLayer(t, layer, root)
	}

	hostRoot := t.TempDir()
	hostPlugins := filepath.Join(hostRoot, "plugins")
	hostConfig := filepath.Join(hostRoot, "config")

	deploymentRoot := filepath.Join(t.TempDir(), "deployment")
	copyTestFile(t, pluginsIndex, filepath.Join(deploymentRoot, "plugins", "index.json"))
	for name, archive := range archiveInputs {
		copyTestFile(t, archive, filepath.Join(deploymentRoot, "plugins", name+".tar.gz"))
	}
	copyTestFile(t, direnvToml, filepath.Join(deploymentRoot, "config", "direnv", "direnv.toml"))
	copyTestFile(t, magicContextJsonc, filepath.Join(deploymentRoot, "config", "cortexkit", "magic-context.jsonc"))

	shimDir := filepath.Join(hostRoot, "bin")
	writeExecutable(t, filepath.Join(shimDir, "containerd"),
		"#!/bin/sh\necho 'containerd github.com/containerd/containerd/v2 v2.1.9 0000000000000000000000000000000000000000'\n")
	writeExecutable(t, filepath.Join(shimDir, "ctr"),
		"#!/bin/sh\necho 'ctr github.com/containerd/containerd/v2 v2.1.9 0000000000000000000000000000000000000000'\n")

	deployCmd := exec.Command(deployBin,
		"--deployment-root", deploymentRoot,
		"--plugin-dir", hostPlugins,
		"--config-dir", hostConfig)
	deployCmd.Env = append(os.Environ(),
		"PATH="+shimDir+string(os.PathListSeparator)+os.Getenv("PATH"),
		"BRAVE_API_KEY=mount-test-key",
	)
	if out, err := deployCmd.CombinedOutput(); err != nil {
		t.Fatalf("deploy failed while staging mounted plugins/config (err=%v): %s", err, out)
	}

	for _, name := range []string{"current-time", "direnv", "no-bash-contract", "count-deepseek-tokens", "magic-context"} {
		info, err := os.Stat(filepath.Join(hostPlugins, name))
		if err != nil || !info.IsDir() {
			t.Fatalf("deploy did not stage plugin directory %s: %v", name, err)
		}
	}
	if _, err := os.Stat(filepath.Join(hostPlugins, "opencode-magic-context")); err == nil {
		t.Fatalf("deploy staged legacy plugin directory opencode-magic-context; want magic-context")
	}
	for _, path := range []string{
		"current-time/index.ts",
		"direnv/index.ts",
		"no-bash-contract/index.ts",
		"count-deepseek-tokens/index.ts",
		"count-deepseek-tokens/count_tokens.py",
		"magic-context/models/Xenova/all-MiniLM-L6-v2/config.json",
		"magic-context/models/Xenova/all-MiniLM-L6-v2/onnx/model_quantized.onnx",
	} {
		if _, err := os.Stat(filepath.Join(hostPlugins, path)); err != nil {
			t.Fatalf("staged plugin payload %s is missing: %v", path, err)
		}
	}
	stagedDirenvToml, err := os.ReadFile(filepath.Join(hostConfig, "direnv", "direnv.toml"))
	if err != nil || !strings.Contains(string(stagedDirenvToml), "/root/dev/") {
		t.Fatalf("deploy did not stage config/direnv/direnv.toml with the /root/dev/ allowlist: %v %s", err, stagedDirenvToml)
	}
	if _, err := os.Stat(filepath.Join(hostConfig, "cortexkit", "magic-context.jsonc")); err != nil {
		t.Fatalf("deploy did not stage config/cortexkit/magic-context.jsonc: %v", err)
	}

	// The runtime mount destination /config/opencode/plugins must exist in the
	// mounted config tree before the plugin directory is bound over it.
	if err := os.MkdirAll(filepath.Join(hostConfig, "opencode", "plugins"), 0o755); err != nil {
		t.Fatalf("create mounted config plugin mountpoint: %v", err)
	}

	mountedArgs := func(root string, extra ...string) []string {
		args := bwrapBaseArgs(root)
		args = append(args,
			"--bind", hostConfig, "/config",
			"--bind", hostPlugins, "/config/opencode/plugins",
		)
		return append(args, extra...)
	}
	runMounted := func(extra ...string) (string, error) {
		out, err := exec.Command("bwrap", mountedArgs(root, extra...)...).CombinedOutput()
		return string(out), err
	}
	runMountedWithInput := func(input string, extra ...string) (string, error) {
		cmd := exec.Command("bwrap", mountedArgs(root, extra...)...)
		cmd.Stdin = strings.NewReader(input)
		out, err := cmd.CombinedOutput()
		return string(out), err
	}

	// Confirm the settled plugin directory names and config paths are visible
	// at their runtime locations, and that no legacy flat plugin path remains.
	runtimeCheck := `const fs = require("node:fs");
const expected = [
  "/config/opencode/plugins/current-time/index.ts",
  "/config/opencode/plugins/direnv/index.ts",
  "/config/opencode/plugins/no-bash-contract/index.ts",
  "/config/opencode/plugins/count-deepseek-tokens/index.ts",
  "/config/opencode/plugins/count-deepseek-tokens/count_tokens.py",
  "/config/opencode/plugins/magic-context/models/Xenova/all-MiniLM-L6-v2/config.json",
  "/config/opencode/plugins/magic-context/node_modules/onnxruntime-node",
  "/config/direnv/direnv.toml",
  "/config/cortexkit/magic-context.jsonc",
];
const absent = [
  "/config/opencode/plugins/opencode-magic-context",
  "/config/opencode/plugins/current-time.ts",
  "/config/opencode/plugins/direnv.ts",
  "/config/opencode/plugins/no-bash-contract.ts",
  "/config/opencode/plugins/count_deepseek_tokens.ts",
];
for (const path of expected) console.log("expected " + path + "=" + fs.existsSync(path));
for (const path of absent) console.log("absent " + path + "=" + fs.existsSync(path));
`
	runtimeOut, runtimeErr := runMounted("--setenv", "BUN_BE_BUN", "1", "/bin/opencode", "-e", runtimeCheck)
	if runtimeErr != nil {
		t.Fatalf("runtime mount visibility check failed (err=%v): %s", runtimeErr, runtimeOut)
	}
	for _, line := range strings.Split(strings.TrimSpace(runtimeOut), "\n") {
		if strings.HasPrefix(line, "expected ") && strings.HasSuffix(line, "=false") {
			t.Fatalf("mounted runtime path missing: %s", line)
		}
		if strings.HasPrefix(line, "absent ") && strings.HasSuffix(line, "=true") {
			t.Fatalf("legacy flat plugin path unexpectedly present: %s", line)
		}
	}

	configOut, configErr := runMounted("--setenv", "BUN_BE_BUN", "1", "/bin/opencode", "-e",
		`const fs = require("node:fs"); console.log(fs.readFileSync("/config/direnv/direnv.toml", "utf8")); console.log(fs.readFileSync("/config/cortexkit/magic-context.jsonc", "utf8"));`)
	if configErr != nil {
		t.Fatalf("reading mounted config failed (err=%v): %s", configErr, configOut)
	}
	if !strings.Contains(configOut, "/root/dev/") || !strings.Contains(configOut, `"local_runtime": "native"`) {
		t.Fatalf("mounted config contents are wrong: %s", configOut)
	}

	// P3 patch must be present in the staged plugin bundle so ORT honors the
	// cgroup-derived thread cap.
	transformersPath, err := findTransformersBundle(filepath.Join(hostPlugins, "magic-context/dist"))
	if err != nil {
		t.Fatalf("%v", err)
	}
	transformers, err := os.ReadFile(transformersPath)
	if err != nil {
		t.Fatalf("read transformers bundle %s: %v", transformersPath, err)
	}
	if !strings.Contains(string(transformers), "MAGIC_CONTEXT_INTRA_OP_THREADS") {
		t.Fatalf("plugin's transformers bundle is missing the intra-op thread cap patch (P3): %s", transformersPath)
	}

	// ORT loads from the mounted plugin tree at /config/opencode/plugins/magic-context.
	ortProbe := `const path = "/config/opencode/plugins/magic-context";
const ort = require(path + "/node_modules/onnxruntime-node");
const model = path + "/models/Xenova/all-MiniLM-L6-v2/onnx/model_quantized.onnx";
(async () => {
  const session = await ort.InferenceSession.create(model, { intraOpNumThreads: 1 });
  console.log("ORT_OK inputs=" + session.inputNames.join(","));
})().catch((error) => {
  console.error("ORT_FAIL", error && error.message);
  process.exit(1);
});
`
	if err := os.WriteFile(filepath.Join(root, "ort_probe.cjs"), []byte(ortProbe), 0o644); err != nil {
		t.Fatalf("write ort probe: %v", err)
	}
	ortOut, ortErr := runMounted("--setenv", "BUN_BE_BUN", "1", "/bin/opencode", "/ort_probe.cjs")
	if !ortRe.MatchString(ortOut) {
		t.Fatalf("onnxruntime-node session did not load from mounted plugin (err=%v): %s", ortErr, ortOut)
	}

	// The entrypoint seeds /data against the mounted plugin path.
	seedOut, seedErr := runMounted("--setenv", "BUN_BE_BUN", "1",
		"/bin/entrypoint", "-e", `console.log("SEED_OK")`)
	if seedErr != nil || !strings.Contains(seedOut, "SEED_OK") {
		t.Fatalf("entrypoint failed with mounted plugins (err=%v): %s", seedErr, seedOut)
	}
	modelLink := filepath.Join(root, modelLinkRel)
	linkTarget, err := os.Readlink(modelLink)
	if err != nil || linkTarget != bundledModel {
		t.Fatalf("seeded /data model symlink target = %q, want %q (%v)", linkTarget, bundledModel, err)
	}
	seedCheck := `const fs = require("node:fs");
const model = "/data/models/Xenova/all-MiniLM-L6-v2";
const stat = fs.statSync(model);
console.log("MODEL_IS_DIR=" + stat.isDirectory());
console.log("RESOLUTION=" + fs.existsSync("/data/models/.pooling-metadata/6f1b7d474d1fe77ecfbaccaf01cd42866377ac26806b644145f80275276e1bdb/resolution.json"));
`
	seedCheckOut, seedCheckErr := runMounted("--setenv", "BUN_BE_BUN", "1", "/bin/opencode", "-e", seedCheck)
	if seedCheckErr != nil || !strings.Contains(seedCheckOut, "MODEL_IS_DIR=true") || !strings.Contains(seedCheckOut, "RESOLUTION=true") {
		t.Fatalf("entrypoint seeding does not resolve through the mounted plugin path (err=%v): %s", seedCheckErr, seedCheckOut)
	}

	// DeepSeek tokenizer runs from the mounted plugin using the image's CPython.
	tokenizerOut, tokenizerErr := runMountedWithInput("Hello, DeepSeek!\n",
		"--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/opt/cpython/bin/python3.15", "/config/opencode/plugins/count-deepseek-tokens/count_tokens.py")
	if tokenizerErr != nil {
		t.Fatalf("mounted DeepSeek tokenizer failed (err=%v): %s", tokenizerErr, tokenizerOut)
	}
	var tokenReport struct {
		TokenCount int `json:"token_count"`
	}
	if err := json.Unmarshal([]byte(strings.TrimSpace(tokenizerOut)), &tokenReport); err != nil {
		t.Fatalf("mounted DeepSeek tokenizer returned invalid JSON (%v): %s", err, tokenizerOut)
	}
	if tokenReport.TokenCount <= 0 {
		t.Fatalf("mounted DeepSeek tokenizer reported token_count=%d, want > 0: %s", tokenReport.TokenCount, tokenizerOut)
	}

	t.Logf("mounted plugin smoke test passed")
}

func copyTestFile(t *testing.T, src, dest string) {
	t.Helper()
	data, err := os.ReadFile(src)
	if err != nil {
		t.Fatalf("read %s: %v", src, err)
	}
	if err := os.MkdirAll(filepath.Dir(dest), 0o755); err != nil {
		t.Fatalf("create parent of %s: %v", dest, err)
	}
	if err := os.WriteFile(dest, data, 0o644); err != nil {
		t.Fatalf("write %s: %v", dest, err)
	}
}

func writeExecutable(t *testing.T, path, contents string) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatalf("create parent of %s: %v", path, err)
	}
	if err := os.WriteFile(path, []byte(contents), 0o755); err != nil {
		t.Fatalf("write %s: %v", path, err)
	}
}
