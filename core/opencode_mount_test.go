// Mounted-plugin integration test for //core:opencode_image.
//
// The image no longer bakes plugins or deployment config. This test stages the
// real deployment inputs with the real deploy executable into simulated host
// plugin/config directories, composes the image layers, then mounts those host
// directories at /config/opencode/plugins and /config under bubblewrap — the
// same paths a runtime mount uses — and exercises the container against them.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"syscall"
	"testing"
	"time"
)

var ortRe = regexp.MustCompile(`ORT_OK inputs=input_ids`)

var selectedSkills = []string{
	"api-contracts-philosophy",
	"ascii-concept-maps",
	"code-philosophy",
	"code-review",
	"concurrency-philosophy",
	"data-schema-philosophy",
	"dnn-latest",
	"engineering-blog-trends",
	"frontend-philosophy",
	"grilling",
	"internal-logic-philosophy",
	"plan-protocol",
	"save-youtube-playlist",
	"testing-philosophy",
	"video-search",
}

func parseNiceFromStat(t *testing.T, output string) int {
	t.Helper()
	for _, line := range strings.Split(strings.TrimSpace(output), "\n") {
		idx := strings.LastIndex(line, ") ")
		if idx < 0 {
			continue
		}
		fields := strings.Fields(line[idx+2:])
		if len(fields) < 17 {
			continue
		}
		var nice int
		if _, err := fmt.Sscanf(fields[16], "%d", &nice); err != nil {
			t.Fatalf("parse nice field from /proc/self/stat %q: %v", line, err)
		}
		return nice
	}
	t.Fatalf("no /proc/self/stat line found in output: %q", output)
	return 0
}

func TestOpencodeMountedPlugins(t *testing.T) {
	var testArgs []string
	for _, arg := range os.Args[1:] {
		if strings.HasPrefix(arg, "-") {
			break
		}
		testArgs = append(testArgs, arg)
	}
	if len(testArgs) != 26 {
		t.Fatalf("expected 26 test inputs (3 image layers, deploy, plugin index, 5 plugin archives, 2 legacy config files, skills tar, V2 config, 2 agents, philosophy instructions, MCP bundle, 3 systemd units, NativeLink binary, NativeLink config, NativeLink worker entrypoint, Browse config, bwrap wrapper), got %d: %v", len(testArgs), testArgs)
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
	skillsTar := resolveTestPath(t, testArgs[12])
	opencodeJsonc := resolveTestPath(t, testArgs[13])
	minimalMd := resolveTestPath(t, testArgs[14])
	maximalMd := resolveTestPath(t, testArgs[15])
	philosophyMd := resolveTestPath(t, testArgs[16])
	braveIndex := resolveTestPath(t, testArgs[17])
	opencodeUnit := resolveTestPath(t, testArgs[18])
	nativelinkUnit := resolveTestPath(t, testArgs[19])
	dashboardUnit := resolveTestPath(t, testArgs[20])
	nativelinkBin := resolveTestPath(t, testArgs[21])
	nativelinkConfig := resolveTestPath(t, testArgs[22])
	nativelinkWorkerEntrypoint := resolveTestPath(t, testArgs[23])
	browseConfig := resolveTestPath(t, testArgs[24])
	bwrap := resolveTestPath(t, testArgs[25])

	if _, err := os.Stat(bwrap); err != nil {
		t.Fatalf("opencode_mount_test: Bazel bwrap wrapper is missing at %s: %v", bwrap, err)
	}

	root := t.TempDir()
	for _, layer := range layers {
		extractLayer(t, layer, root)
	}

	hostRoot := t.TempDir()
	hostPlugins := filepath.Join(hostRoot, "plugins")
	hostConfig := filepath.Join(hostRoot, "config")
	hostData := filepath.Join(hostRoot, "data")
	hostSystemd := filepath.Join(hostRoot, "systemd")
	hostBinDir := filepath.Join(hostRoot, "usr-local-bin")
	hostNativelinkDir := filepath.Join(hostRoot, "etc-nativelink")
	credentialFile := filepath.Join(hostRoot, "credentials", "opencode.env.cred")
	passwordCredentialFile := filepath.Join(hostRoot, "credentials", "opencode-password.cred")
	credentialNamesFile := filepath.Join(hostRoot, "credential-names")
	envInputFile := filepath.Join(hostRoot, "env-input")
	passwordInputFile := filepath.Join(hostRoot, "password-input")

	deploymentRoot := filepath.Join(t.TempDir(), "deployment")
	copyTestFile(t, pluginsIndex, filepath.Join(deploymentRoot, "plugins", "index.json"))
	for name, archive := range archiveInputs {
		copyTestFile(t, archive, filepath.Join(deploymentRoot, "plugins", name+".tar.gz"))
	}
	extractLayer(t, skillsTar, deploymentRoot)
	copyTestFile(t, direnvToml, filepath.Join(deploymentRoot, "config", "direnv", "direnv.toml"))
	copyTestFile(t, magicContextJsonc, filepath.Join(deploymentRoot, "config", "cortexkit", "magic-context.jsonc"))
	copyTestFile(t, opencodeJsonc, filepath.Join(deploymentRoot, "config", "opencode", "opencode.jsonc"))
	copyTestFile(t, browseConfig, filepath.Join(deploymentRoot, "config", "browse", "config.json"))
	copyTestFile(t, minimalMd, filepath.Join(deploymentRoot, "config", "opencode", "agents", "minimal.md"))
	copyTestFile(t, maximalMd, filepath.Join(deploymentRoot, "config", "opencode", "agents", "maximal.md"))
	copyTestFile(t, philosophyMd, filepath.Join(deploymentRoot, "config", "opencode", "philosophy.md"))
	copyTestFile(t, braveIndex, filepath.Join(deploymentRoot, "config", "opencode", "mcp", "brave-search", "index.js"))
	copyTestFile(t, opencodeUnit, filepath.Join(deploymentRoot, "systemd", "harness-opencode.service"))
	copyTestFile(t, nativelinkUnit, filepath.Join(deploymentRoot, "systemd", "harness-nativelink.service"))
	copyTestFile(t, dashboardUnit, filepath.Join(deploymentRoot, "systemd", "harness-dashboard.service"))
	copyTestFile(t, nativelinkBin, filepath.Join(deploymentRoot, "bin", "nativelink"))
	if err := os.Chmod(filepath.Join(deploymentRoot, "bin", "nativelink"), 0o555); err != nil {
		t.Fatalf("chmod nativelink deployment input: %v", err)
	}
	copyTestFile(t, nativelinkWorkerEntrypoint, filepath.Join(deploymentRoot, "bin", "nativelink-worker-entrypoint"))
	if err := os.Chmod(filepath.Join(deploymentRoot, "bin", "nativelink-worker-entrypoint"), 0o555); err != nil {
		t.Fatalf("chmod nativelink worker entrypoint deployment input: %v", err)
	}
	copyTestFile(t, nativelinkConfig, filepath.Join(deploymentRoot, "nativelink", "config.json5"))
	for _, archive := range []string{"opencode-container.tar", "dashboard-container.tar"} {
		if err := os.WriteFile(filepath.Join(deploymentRoot, archive), []byte("placeholder-image-archive"), 0o644); err != nil {
			t.Fatalf("write deployment image archive %s: %v", archive, err)
		}
	}

	shimDir := filepath.Join(hostRoot, "bin")
	writeExecutable(t, filepath.Join(shimDir, "containerd"),
		"#!/bin/sh\necho 'containerd github.com/containerd/containerd/v2 v2.1.9 0000000000000000000000000000000000000000'\n")
	writeExecutable(t, filepath.Join(shimDir, "ctr"),
		"#!/bin/sh\n"+
			"if [ \"$1\" = images ] && [ \"$2\" = import ]; then\n"+
			"  exit 0\n"+
			"fi\n"+
			"if [ \"$1\" = images ] && [ \"$2\" = ls ]; then\n"+
			"  printf 'harness/opencode:latest\\nharness/dashboard:latest\\n'\n"+
			"  exit 0\n"+
			"fi\n"+
			"echo 'ctr github.com/containerd/containerd/v2 v2.1.9 0000000000000000000000000000000000000000'\n")
	systemdCredsShim := filepath.Join(shimDir, "systemd-creds")
	writeExecutable(t, systemdCredsShim,
		"#!/bin/sh\n"+
			"set -eu\n"+
			"if [ \"$1\" != encrypt ] || [ \"$2\" != --with-key=host ]; then\n"+
			"  echo 'unexpected systemd-creds arguments' >&2\n"+
			"  exit 1\n"+
			"fi\n"+
			"case \"$3\" in\n"+
			"  --name=opencode-env)\n"+
			"    printf '%s\\n' \"$3\" >> '"+credentialNamesFile+"'\n"+
			"    cp \"$4\" '"+envInputFile+"'\n"+
			"    printf 'CIPHERTEXT-opencode-env\\n' > \"$5\"\n"+
			"    ;;\n"+
			"  --name=opencode-password)\n"+
			"    printf '%s\\n' \"$3\" >> '"+credentialNamesFile+"'\n"+
			"    cp \"$4\" '"+passwordInputFile+"'\n"+
			"    printf 'CIPHERTEXT-opencode-password\\n' > \"$5\"\n"+
			"    ;;\n"+
			"  *)\n"+
			"    echo \"unexpected credential name: $3\" >&2\n"+
			"    exit 1\n"+
			"    ;;\n"+
			"esac\n")

	deployCmd := exec.Command(deployBin,
		"--deployment-root", deploymentRoot,
		"--plugin-dir", hostPlugins,
		"--config-dir", hostConfig,
		"--data-dir", hostData,
		"--systemd-dir", hostSystemd,
		"--bin-dir", hostBinDir,
		"--nativelink-dir", hostNativelinkDir,
		"--credential-file", credentialFile,
		"--password-credential-file", passwordCredentialFile,
		"--systemd-creds", systemdCredsShim)
	deployEnv := []string{
		"PATH=" + shimDir + string(os.PathListSeparator) + os.Getenv("PATH"),
		"BRAVE_API_KEY=mount-test-key",
		"OPENCODE_CORS=https://code.cmposer.cc",
		"HOME=" + hostRoot,
	}
	deployCmd.Env = deployEnv
	deployOutput, err := deployCmd.CombinedOutput()
	if err != nil {
		t.Fatalf("deploy failed while staging mounted plugins/config (err=%v): %s", err, deployOutput)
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
	stagedBrowseConfigRaw, err := os.ReadFile(filepath.Join(hostConfig, "browse", "config.json"))
	if err != nil {
		t.Fatalf("deploy did not stage config/browse/config.json: %v", err)
	}
	var stagedBrowseConfig map[string]any
	if err := json.Unmarshal(stagedBrowseConfigRaw, &stagedBrowseConfig); err != nil {
		t.Fatalf("staged config/browse/config.json is not valid JSON: %v\n%s", err, stagedBrowseConfigRaw)
	}
	if stagedBrowseConfig["hostname"] != "0.0.0.0" {
		t.Fatalf("staged config/browse/config.json hostname = %#v, want 0.0.0.0", stagedBrowseConfig["hostname"])
	}

	// V2 OpenCode config, agent, MCP bundle, selected skills, shared
	// Playwright package, and systemd units must all be staged.
	opencodeConfigPath := filepath.Join(hostConfig, "opencode", "opencode.jsonc")
	opencodeConfigRaw, err := os.ReadFile(opencodeConfigPath)
	if err != nil {
		t.Fatalf("deploy did not stage config/opencode/opencode.jsonc: %v", err)
	}
	var opencodeConfig map[string]any
	if err := json.Unmarshal(opencodeConfigRaw, &opencodeConfig); err != nil {
		t.Fatalf("staged opencode.jsonc is not valid JSON: %v\n%s", err, opencodeConfigRaw)
	}
	for _, v1Key := range []string{"permission", "tools", "disabled_providers"} {
		if _, present := opencodeConfig[v1Key]; present {
			t.Fatalf("staged V2 opencode.jsonc still contains V1 key %q", v1Key)
		}
	}
	if opencodeConfig["default_agent"] != "minimal" {
		t.Fatalf("staged V2 opencode.jsonc default_agent = %#v, want minimal", opencodeConfig["default_agent"])
	}
	agentsConfig, ok := opencodeConfig["agents"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing agents object: %#v", opencodeConfig["agents"])
	}
	for _, id := range []string{"build", "plan", "general", "explore"} {
		agent, ok := agentsConfig[id].(map[string]any)
		if !ok || agent["disabled"] != true {
			t.Fatalf("staged V2 opencode.jsonc agents.%s.disabled = %#v, want true", id, agentsConfig[id])
		}
	}
	for _, id := range []string{"compaction", "title", "summary"} {
		if _, present := agentsConfig[id]; present {
			t.Fatalf("staged V2 opencode.jsonc unexpectedly configures hidden internal agent %s: %#v", id, agentsConfig[id])
		}
	}
	skillsValue, ok := opencodeConfig["skills"].([]any)
	if !ok || len(skillsValue) != 1 || skillsValue[0] != "/config/opencode/skills" {
		t.Fatalf("staged V2 opencode.jsonc skills = %#v, want [/config/opencode/skills]", opencodeConfig["skills"])
	}
	instructionsValue, ok := opencodeConfig["instructions"].([]any)
	if !ok || len(instructionsValue) != 1 || instructionsValue[0] != "/config/opencode/philosophy.md" {
		t.Fatalf("staged V2 opencode.jsonc instructions = %#v, want [/config/opencode/philosophy.md]", opencodeConfig["instructions"])
	}
	permissions, ok := opencodeConfig["permissions"].([]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing the permissions array: %#v", opencodeConfig["permissions"])
	}
	hasPermission := func(action, resource, effect string) bool {
		for _, raw := range permissions {
			rule, ok := raw.(map[string]any)
			if !ok {
				continue
			}
			if rule["action"] == action && rule["resource"] == resource && rule["effect"] == effect {
				return true
			}
		}
		return false
	}
	for _, want := range []struct{ action, resource, effect string }{
		{"*", "*", "allow"},
		{"read", "*.env", "deny"},
		{"read", "*.env.*", "deny"},
	} {
		if !hasPermission(want.action, want.resource, want.effect) {
			t.Fatalf("staged V2 opencode.jsonc permissions missing %s %s -> %s: %#v",
				want.action, want.resource, want.effect, permissions)
		}
	}
	if hasPermission("question", "*", "deny") {
		t.Fatalf("staged V2 opencode.jsonc permissions must not deny question: %#v", permissions)
	}
	if !hasPermission("skill", "plan-protocol", "deny") {
		t.Fatalf("staged V2 opencode.jsonc permissions missing skill plan-protocol -> deny: %#v", permissions)
	}
	restrictedSkills := []string{"dnn-latest", "engineering-blog-trends", "video-search", "save-youtube-playlist"}
	for _, skill := range restrictedSkills {
		if hasPermission("skill", skill, "deny") {
			t.Fatalf("staged V2 opencode.jsonc permissions unexpectedly deny skill %s globally: %#v", skill, permissions)
		}
	}
	providers, ok := opencodeConfig["providers"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing providers: %#v", opencodeConfig["providers"])
	}
	provider, ok := providers["opencode-go"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing providers.opencode-go: %#v", providers)
	}
	providerModels, ok := provider["models"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing providers.opencode-go.models: %#v", provider)
	}
	providerModel, ok := providerModels["deepseek-v4.1-flash"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing providers.opencode-go.models.deepseek-v4.1-flash: %#v", providerModels)
	}
	limits, ok := providerModel["limit"].(map[string]any)
	if !ok || limits["context"] != float64(400000) || limits["output"] != float64(384000) {
		t.Fatalf("staged V2 opencode.jsonc provider limits = %#v, want context=400000 output=384000", providerModel["limit"])
	}
	mcpConfig, ok := opencodeConfig["mcp"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing mcp object: %#v", opencodeConfig["mcp"])
	}
	mcpServers, ok := mcpConfig["servers"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing mcp.servers: %#v", mcpConfig)
	}
	braveServer, ok := mcpServers["brave-search"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing mcp.servers.brave-search: %#v", mcpServers)
	}
	braveEnv, ok := braveServer["environment"].(map[string]any)
	if !ok || braveEnv["BUN_BE_BUN"] != "1" || braveEnv["BRAVE_API_KEY"] != "{env:BRAVE_API_KEY}" {
		t.Fatalf("staged V2 opencode.jsonc mcp.servers.brave-search.environment = %#v, want BUN_BE_BUN=1 and BRAVE_API_KEY={env:BRAVE_API_KEY}", braveServer["environment"])
	}
	commandSlice, _ := braveServer["command"].([]any)
	commandParts := make([]string, 0, len(commandSlice))
	for _, part := range commandSlice {
		if text, ok := part.(string); ok {
			commandParts = append(commandParts, text)
		}
	}
	if strings.Join(commandParts, " ") != "/bin/bun /config/opencode/mcp/brave-search/index.js" {
		t.Fatalf("staged MCP command = %q, want /bin/bun /config/opencode/mcp/brave-search/index.js", strings.Join(commandParts, " "))
	}
	browseServer, ok := mcpServers["browse"].(map[string]any)
	if !ok {
		t.Fatalf("staged V2 opencode.jsonc is missing mcp.servers.browse: %#v", mcpServers)
	}
	if browseServer["type"] != "local" {
		t.Fatalf("staged V2 opencode.jsonc mcp.servers.browse.type = %#v, want local", browseServer["type"])
	}
	if _, hasURL := browseServer["url"]; hasURL {
		t.Fatalf("staged V2 opencode.jsonc mcp.servers.browse unexpectedly has remote url: %#v", browseServer)
	}
	browseCommandSlice, _ := browseServer["command"].([]any)
	browseCommandParts := make([]string, 0, len(browseCommandSlice))
	for _, part := range browseCommandSlice {
		if text, ok := part.(string); ok {
			browseCommandParts = append(browseCommandParts, text)
		}
	}
	if strings.Join(browseCommandParts, " ") != "/bin/browse mcp" {
		t.Fatalf("staged Browse MCP command = %q, want /bin/browse mcp", strings.Join(browseCommandParts, " "))
	}
	browseEnv, ok := browseServer["environment"].(map[string]any)
	if !ok || browseEnv["OPENCODE_BROWSER_AUTO_UPDATE"] != "off" || browseEnv["OPENCODE_BROWSER_PORT"] != "19988" {
		t.Fatalf("staged V2 opencode.jsonc mcp.servers.browse.environment = %#v, want OPENCODE_BROWSER_AUTO_UPDATE=off and OPENCODE_BROWSER_PORT=19988", browseServer["environment"])
	}
	if opencodeConfig["shell"] != "/bin/opencode-shell" {
		t.Fatalf("staged opencode.jsonc shell = %#v, want /bin/opencode-shell", opencodeConfig["shell"])
	}
	if string(opencodeConfigRaw) == "" || strings.Contains(string(opencodeConfigRaw), "npx") {
		t.Fatalf("staged opencode.jsonc unexpectedly references npx or is empty")
	}

	minimalRaw, err := os.ReadFile(filepath.Join(hostConfig, "opencode", "agents", "minimal.md"))
	if err != nil || !strings.Contains(string(minimalRaw), "name: minimal") {
		t.Fatalf("deploy did not stage config/opencode/agents/minimal.md: %v %s", err, minimalRaw)
	}
	for _, skill := range restrictedSkills {
		if !strings.Contains(string(minimalRaw), "resource: "+skill+"\n    effect: deny") {
			t.Fatalf("staged config/opencode/agents/minimal.md does not deny skill %s: %s", skill, minimalRaw)
		}
	}
	maximalRaw, err := os.ReadFile(filepath.Join(hostConfig, "opencode", "agents", "maximal.md"))
	if err != nil || !strings.Contains(string(maximalRaw), "name: maximal") {
		t.Fatalf("deploy did not stage config/opencode/agents/maximal.md: %v %s", err, maximalRaw)
	}
	if strings.Contains(string(maximalRaw), "effect: deny") {
		t.Fatalf("staged config/opencode/agents/maximal.md still contains a deny rule: %s", maximalRaw)
	}
	if !strings.Contains(string(maximalRaw), "effect: allow") {
		t.Fatalf("staged config/opencode/agents/maximal.md does not keep allow rules: %s", maximalRaw)
	}
	for _, retired := range []string{"assistant.md", "search.md"} {
		if _, err := os.Stat(filepath.Join(hostConfig, "opencode", "agents", retired)); !errors.Is(err, os.ErrNotExist) {
			t.Fatalf("deploy unexpectedly staged retired agent %s: %v", retired, err)
		}
	}
	philosophyRaw, err := os.ReadFile(filepath.Join(hostConfig, "opencode", "philosophy.md"))
	if err != nil || !strings.Contains(string(philosophyRaw), "`code-philosophy`") {
		t.Fatalf("deploy did not stage config/opencode/philosophy.md: %v %s", err, philosophyRaw)
	}
	braveBundle, err := os.ReadFile(filepath.Join(hostConfig, "opencode", "mcp", "brave-search", "index.js"))
	if err != nil || len(braveBundle) == 0 || !strings.Contains(string(braveBundle), "brave-search-mcp-server") {
		t.Fatalf("deploy did not stage config/opencode/mcp/brave-search/index.js: %v (bytes=%d)", err, len(braveBundle))
	}

	for _, skill := range selectedSkills {
		skillPath := filepath.Join(hostConfig, "opencode", "skills", skill, "SKILL.md")
		skillRaw, err := os.ReadFile(skillPath)
		if err != nil || len(skillRaw) == 0 {
			t.Fatalf("staged skill %s/SKILL.md is missing or empty: %v", skill, err)
		}
	}
	for _, packagePath := range []string{
		"opencode/skills/node_modules/playwright/package.json",
		"opencode/skills/node_modules/playwright-core/package.json",
	} {
		if _, err := os.Stat(filepath.Join(hostConfig, packagePath)); err != nil {
			t.Fatalf("staged shared Playwright package %s is missing: %v", packagePath, err)
		}
	}
	for _, omitted := range []string{
		"opencode/skills/plan-review",
		"opencode/skills/prune-opencode-db",
		"opencode/skills/bazel-agents",
		"opencode/skills/parallel-inbox",
		"opencode/skills/stackctl-logs",
		"opencode/skills/video-search/tests",
		"opencode/commands",
	} {
		if _, err := os.Stat(filepath.Join(hostConfig, omitted)); err == nil {
			t.Fatalf("staged config unexpectedly contains omitted path %s", omitted)
		}
	}

	stagedOpencodeUnit, err := os.ReadFile(filepath.Join(hostSystemd, "harness-opencode.service"))
	if err != nil {
		t.Fatalf("deploy did not stage harness-opencode.service: %v", err)
	}
	stagedOpencodeText := string(stagedOpencodeUnit)
	for _, want := range []string{
		"harness/opencode:latest",
		"Environment=OPENCODE_PORT=4096",
		"/bin/entrypoint serve --hostname 127.0.0.1 --port ${OPENCODE_PORT}",
		"src=/var/lib/opencode/config,dst=/config,options=rbind",
		"src=/var/lib/opencode/plugins,dst=/config/opencode/plugins",
		"src=/var/lib/opencode/dev,dst=/root/dev",
		"LoadCredentialEncrypted=opencode-env:/etc/opencode/credentials/opencode.env.cred",
		"LoadCredentialEncrypted=opencode-password:/etc/opencode/credentials/opencode-password.cred",
		"Environment=NATIVELINK_HOST=127.0.0.1",
		"Environment=NATIVELINK_PORT=50051",
		"Environment=NATIVELINK_SCHEME=grpc",
		"Environment=MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log",
		"--net-host",
		"--env-file ${CREDENTIALS_DIRECTORY}/opencode-env",
		"--env OPENCODE_PASSWORD_FILE=/run/opencode-password",
		"--env NATIVELINK_HOST=${NATIVELINK_HOST}",
		"--env NATIVELINK_PORT=${NATIVELINK_PORT}",
		"--env NATIVELINK_SCHEME=${NATIVELINK_SCHEME}",
		"--env MAGIC_CONTEXT_LOG_PATH=${MAGIC_CONTEXT_LOG_PATH}",
	} {
		if !strings.Contains(stagedOpencodeText, want) {
			t.Fatalf("staged harness-opencode.service missing %q:\n%s", want, stagedOpencodeText)
		}
	}
	if strings.Contains(stagedOpencodeText, "src=/var/lib/opencode/config,dst=/config,options=rbind:ro") {
		t.Fatalf("staged harness-opencode.service mounts /config read-only:\n%s", stagedOpencodeText)
	}
	if strings.Contains(stagedOpencodeText, "src=${CREDENTIALS_DIRECTORY},dst=") {
		t.Fatalf("staged harness-opencode.service mounts the whole credentials directory:\n%s", stagedOpencodeText)
	}
	credentialMountLines := 0
	for _, line := range strings.Split(stagedOpencodeText, "\n") {
		if !strings.Contains(line, "--mount") || !strings.Contains(line, "CREDENTIALS_DIRECTORY") {
			continue
		}
		credentialMountLines++
		cleaned := strings.TrimSpace(line)
		cleaned = strings.TrimSpace(strings.TrimSuffix(cleaned, "\\"))
		wantMount := "--mount type=bind,src=${CREDENTIALS_DIRECTORY}/opencode-password,dst=/run/opencode-password,options=rbind:ro"
		if cleaned != wantMount {
			t.Fatalf("staged harness-opencode.service credential mount = %q, want %q:\n%s", cleaned, wantMount, stagedOpencodeText)
		}
	}
	if credentialMountLines != 1 {
		t.Fatalf("staged harness-opencode.service has %d credential mount lines, want 1:\n%s", credentialMountLines, stagedOpencodeText)
	}
	for _, forbidden := range []string{
		"OPENCODE_AUTH",
		"OPENCODE_SERVER_PASSWORD",
		"OPENCODE_PASSWORD=",
	} {
		if strings.Contains(stagedOpencodeText, forbidden) {
			t.Fatalf("staged harness-opencode.service unexpectedly contains %s:\n%s", forbidden, stagedOpencodeText)
		}
	}
	stagedDashboardUnit, err := os.ReadFile(filepath.Join(hostSystemd, "harness-dashboard.service"))
	if err != nil {
		t.Fatalf("deploy did not stage harness-dashboard.service: %v", err)
	}
	stagedDashboardText := string(stagedDashboardUnit)
	for _, want := range []string{
		"harness/dashboard:latest",
		"Environment=DASHBOARD_PORT=9077",
		"Environment=MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log",
		"Environment=OPENCODE_PASSWORD_FILE=/run/opencode-password",
		"UnsetEnvironment=SHELL",
		"LoadCredentialEncrypted=opencode-password:/etc/opencode/credentials/opencode-password.cred",
		"--net-host",
		"--env OPENCODE_PASSWORD_FILE=${OPENCODE_PASSWORD_FILE}",
		"--env MAGIC_CONTEXT_LOG_PATH=${MAGIC_CONTEXT_LOG_PATH}",
		"--mount type=bind,src=${CREDENTIALS_DIRECTORY}/opencode-password,dst=/run/opencode-password,options=rbind:ro",
		"src=/var/lib/opencode/data,dst=/data,options=rbind",
		"src=/var/lib/opencode/config,dst=/config,options=rbind",
		"src=/var/lib/opencode/dev,dst=/root/dev,options=rbind",
		"src=/var/lib/opencode/state,dst=/state,options=rbind",
		"/bin/dashboard --serve --host 127.0.0.1 ${DASHBOARD_PORT}",
	} {
		if !strings.Contains(stagedDashboardText, want) {
			t.Fatalf("staged harness-dashboard.service missing %q:\n%s", want, stagedDashboardText)
		}
	}
	for _, forbidden := range []string{
		"OPENCODE_AUTH",
		"OPENCODE_SERVER_PASSWORD",
		"OPENCODE_PASSWORD=",
		"Environment=SHELL=",
		"--env-file",
		"src=/var/lib/opencode/config,dst=/config,options=rbind:ro",
		"src=${CREDENTIALS_DIRECTORY},dst=",
	} {
		if strings.Contains(stagedDashboardText, forbidden) {
			t.Fatalf("staged harness-dashboard.service unexpectedly contains %s:\n%s", forbidden, stagedDashboardText)
		}
	}
	tokenPath := filepath.Join(hostData, "dashboard-token")
	tokenInfo, err := os.Stat(tokenPath)
	if err != nil {
		t.Fatalf("deploy did not provision the dashboard token at %s: %v", tokenPath, err)
	}
	if !tokenInfo.Mode().IsRegular() || tokenInfo.Mode().Perm() != 0o600 {
		t.Fatalf("dashboard token mode = %v, want regular file 0600", tokenInfo.Mode())
	}
	if stat, ok := tokenInfo.Sys().(*syscall.Stat_t); ok && int(stat.Uid) != os.Geteuid() {
		t.Fatalf("dashboard token uid = %d, want %d", stat.Uid, os.Geteuid())
	}
	tokenRaw, err := os.ReadFile(tokenPath)
	if err != nil {
		t.Fatalf("read dashboard token: %v", err)
	}
	token := strings.TrimSpace(string(tokenRaw))
	if !regexp.MustCompile(`^[0-9a-f]{64}$`).MatchString(token) {
		t.Fatalf("dashboard token is not 64 lowercase hex characters: %q", token)
	}
	stagedNativelinkUnit, err := os.ReadFile(filepath.Join(hostSystemd, "harness-nativelink.service"))
	if err != nil {
		t.Fatalf("deploy did not stage harness-nativelink.service: %v", err)
	}
	if !strings.Contains(string(stagedNativelinkUnit), "ExecStart=/usr/local/bin/nativelink /etc/nativelink/config.json5") {
		t.Fatalf("staged harness-nativelink.service has unexpected ExecStart:\n%s", stagedNativelinkUnit)
	}
	if !strings.Contains(string(stagedNativelinkUnit), "OOMPolicy=continue") {
		t.Fatalf("staged harness-nativelink.service missing OOMPolicy=continue:\n%s", stagedNativelinkUnit)
	}
	if !strings.Contains(string(stagedNativelinkUnit), "RequiresMountsFor=/var/lib/nativelink") {
		t.Fatalf("staged harness-nativelink.service missing RequiresMountsFor=/var/lib/nativelink:\n%s", stagedNativelinkUnit)
	}
	stagedNativelinkBin, err := os.Stat(filepath.Join(hostBinDir, "nativelink"))
	if err != nil || stagedNativelinkBin.Mode().Perm() != 0o555 {
		t.Fatalf("deploy did not stage mode-0555 bin/nativelink: %v", err)
	}
	stagedNativelinkWorkerEntrypoint, err := os.Stat(filepath.Join(hostBinDir, "nativelink-worker-entrypoint"))
	if err != nil || stagedNativelinkWorkerEntrypoint.Mode().Perm() != 0o555 {
		t.Fatalf("deploy did not stage mode-0555 bin/nativelink-worker-entrypoint: %v", err)
	}
	stagedNativelinkConfig, err := os.ReadFile(filepath.Join(hostNativelinkDir, "config.json5"))
	if err != nil {
		t.Fatalf("deploy did not stage nativelink/config.json5: %v", err)
	}
	for _, want := range []string{
		`entrypoint: "/usr/local/bin/nativelink-worker-entrypoint"`,
		`content_path: "/var/lib/nativelink/data/content_path-cas"`,
		`work_directory: "/var/lib/nativelink/work"`,
		`uri: "grpc://127.0.0.1:50061"`,
		`socket_address: "127.0.0.1:50051"`,
		`socket_address: "127.0.0.1:50061"`,
	} {
		if !strings.Contains(string(stagedNativelinkConfig), want) {
			t.Fatalf("staged nativelink/config.json5 missing %q:\n%s", want, stagedNativelinkConfig)
		}
	}
	credentialRaw, err := os.ReadFile(credentialFile)
	if err != nil || strings.Contains(string(credentialRaw), "mount-test-key") || strings.Contains(string(credentialRaw), "https://code.cmposer.cc") || !strings.Contains(string(credentialRaw), "CIPHERTEXT-opencode-env") {
		t.Fatalf("deploy env credential file was not encrypted with the shim: %v %s", err, credentialRaw)
	}
	passwordCredentialRaw, err := os.ReadFile(passwordCredentialFile)
	if err != nil || !strings.Contains(string(passwordCredentialRaw), "CIPHERTEXT-opencode-password") {
		t.Fatalf("deploy password credential file was not encrypted with the shim: %v %s", err, passwordCredentialRaw)
	}
	credentialNamesRaw, err := os.ReadFile(credentialNamesFile)
	if err != nil {
		t.Fatalf("read recorded systemd-creds credential names: %v", err)
	}
	if got := strings.TrimSpace(string(credentialNamesRaw)); got != "--name=opencode-env\n--name=opencode-password" {
		t.Fatalf("systemd-creds credential names = %q, want opencode-env then opencode-password", got)
	}
	envInputRaw, err := os.ReadFile(envInputFile)
	if err != nil || string(envInputRaw) != "BRAVE_API_KEY=mount-test-key\nOPENCODE_CORS=https://code.cmposer.cc\n" {
		t.Fatalf("systemd-creds env input = %q (err=%v), want BRAVE_API_KEY=mount-test-key and OPENCODE_CORS=https://code.cmposer.cc", envInputRaw, err)
	}
	passwordInputRaw, err := os.ReadFile(passwordInputFile)
	if err != nil {
		t.Fatalf("read recorded systemd-creds password input: %v", err)
	}
	passwordInput := string(passwordInputRaw)
	if !strings.HasSuffix(passwordInput, "\n") || strings.Count(passwordInput, "\n") != 1 {
		t.Fatalf("systemd-creds password input has unexpected newlines: %q", passwordInput)
	}
	passwordPlain := strings.TrimSuffix(passwordInput, "\n")
	if len(passwordPlain) != 64 {
		t.Fatalf("generated password length = %d, want 64: %q", len(passwordPlain), passwordPlain)
	}
	for i := 0; i < len(passwordPlain); i++ {
		c := passwordPlain[i]
		if !(c >= '0' && c <= '9') && !(c >= 'a' && c <= 'f') {
			t.Fatalf("generated password contains non-lowercase-hex character %q: %q", c, passwordPlain)
		}
	}
	for label, blob := range map[string]string{
		"env credential file":      string(credentialRaw),
		"password credential file": string(passwordCredentialRaw),
		"env credential input":     string(envInputRaw),
		"staged unit":              stagedOpencodeText,
		"deploy output":            string(deployOutput),
	} {
		if strings.Contains(blob, passwordPlain) {
			t.Fatalf("%s leaked the generated password", label)
		}
	}
	for label, blob := range map[string]string{
		"staged dashboard unit": stagedDashboardText,
		"staged opencode unit":  stagedOpencodeText,
		"deploy output":         string(deployOutput),
		"env credential file":   string(credentialRaw),
		"password credential":   string(passwordCredentialRaw),
		"env credential input":  string(envInputRaw),
		"password input":        string(passwordInputRaw),
	} {
		if strings.Contains(blob, token) {
			t.Fatalf("%s leaked the dashboard token", label)
		}
	}

	// deploy must create the runtime mount destination /config/opencode/plugins
	// in the staged config tree; the unit binds the plugin directory over the
	// /config mount at this path.
	if info, err := os.Stat(filepath.Join(hostConfig, "opencode", "plugins")); err != nil || !info.IsDir() {
		t.Fatalf("deploy did not create the plugin mountpoint in the staged config tree: %v", err)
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
		out, err := exec.Command(bwrap, mountedArgs(root, extra...)...).CombinedOutput()
		return string(out), err
	}
	runMountedWithInput := func(input string, extra ...string) (string, error) {
		cmd := exec.Command(bwrap, mountedArgs(root, extra...)...)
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
  "/config/opencode/opencode.jsonc",
  "/config/opencode/agents/minimal.md",
  "/config/opencode/agents/maximal.md",
  "/config/opencode/philosophy.md",
  "/config/browse/config.json",
  "/config/opencode/mcp/brave-search/index.js",
  "/config/opencode/skills/node_modules/playwright/package.json",
  "/config/opencode/skills/node_modules/playwright-core/package.json",
  "/bin/opencode",
  "/bin/bun",
  "/bin/opencode-shell",
  "/bin/browse",
  "/usr/bin/env",
  "/usr/bin/python3",
  "/usr/bin/yt-dlp",
];
for (const skill of ["api-contracts-philosophy","ascii-concept-maps","code-philosophy","code-review","concurrency-philosophy","data-schema-philosophy","dnn-latest","engineering-blog-trends","frontend-philosophy","grilling","internal-logic-philosophy","plan-protocol","save-youtube-playlist","testing-philosophy","video-search"]) {
  expected.push("/config/opencode/skills/" + skill + "/SKILL.md");
}
const absent = [
  "/config/opencode/plugins/opencode-magic-context",
  "/config/opencode/plugins/current-time.ts",
  "/config/opencode/plugins/direnv.ts",
  "/config/opencode/plugins/no-bash-contract.ts",
  "/config/opencode/plugins/count_deepseek_tokens.ts",
  "/config/opencode/skills/plan-review",
  "/config/opencode/skills/prune-opencode-db",
  "/config/opencode/skills/bazel-agents",
  "/config/opencode/skills/parallel-inbox",
  "/config/opencode/skills/stackctl-logs",
  "/config/opencode/skills/video-search/tests",
  "/config/opencode/commands",
  "/config/opencode/agents/assistant.md",
  "/config/opencode/agents/search.md",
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
			t.Fatalf("unexpected retired path present: %s", line)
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

	// Mounted V2 config must keep the V2 shape and point at the mounted paths.
	v2Check := `const fs = require("node:fs");
const cfg = JSON.parse(fs.readFileSync("/config/opencode/opencode.jsonc", "utf8"));
console.log("V2_SKILLS_ARRAY=" + Array.isArray(cfg.skills));
console.log("V2_SKILLS=" + (Array.isArray(cfg.skills) ? cfg.skills.join(",") : ""));
console.log("V2_V1_PERMISSION=" + Object.prototype.hasOwnProperty.call(cfg, "permission"));
console.log("V2_V1_TOOLS=" + Object.prototype.hasOwnProperty.call(cfg, "tools"));
console.log("V2_V1_DISABLED_PROVIDERS=" + Object.prototype.hasOwnProperty.call(cfg, "disabled_providers"));
console.log("V2_MCP_COMMAND=" + cfg.mcp.servers["brave-search"].command.join(" "));
console.log("V2_BROWSE_TYPE=" + cfg.mcp.servers.browse.type);
console.log("V2_BROWSE_COMMAND=" + cfg.mcp.servers.browse.command.join(" "));
console.log("V2_BROWSE_HAS_URL=" + Object.prototype.hasOwnProperty.call(cfg.mcp.servers.browse, "url"));
console.log("V2_SHELL=" + cfg.shell);
`
	v2Out, v2Err := runMounted("--setenv", "BUN_BE_BUN", "1", "/bin/opencode", "-e", v2Check)
	if v2Err != nil {
		t.Fatalf("mounted V2 config check failed (err=%v): %s", v2Err, v2Out)
	}
	for _, want := range []string{
		"V2_SKILLS_ARRAY=true",
		"V2_SKILLS=/config/opencode/skills",
		"V2_V1_PERMISSION=false",
		"V2_V1_TOOLS=false",
		"V2_V1_DISABLED_PROVIDERS=false",
		"V2_MCP_COMMAND=/bin/bun /config/opencode/mcp/brave-search/index.js",
		"V2_BROWSE_TYPE=local",
		"V2_BROWSE_COMMAND=/bin/browse mcp",
		"V2_BROWSE_HAS_URL=false",
		"V2_SHELL=/bin/opencode-shell",
	} {
		if !strings.Contains(v2Out, want) {
			t.Fatalf("mounted V2 config check missing %q: %s", want, v2Out)
		}
	}

	// Browser scripts must consume PLAYWRIGHT_WS_ENDPOINT rather than hardcoding
	// a host or port.
	for _, scriptPath := range []string{
		"opencode/skills/dnn-latest/scripts/collect.mjs",
		"opencode/skills/engineering-blog-trends/scripts/collect.mjs",
	} {
		script, err := os.ReadFile(filepath.Join(hostConfig, scriptPath))
		if err != nil {
			t.Fatalf("read mounted browser script %s: %v", scriptPath, err)
		}
		text := string(script)
		if !strings.Contains(text, "PLAYWRIGHT_WS_ENDPOINT") {
			t.Fatalf("browser script %s does not reference PLAYWRIGHT_WS_ENDPOINT", scriptPath)
		}
		for _, hardcoded := range []string{"ws://127.0.0.1", "ws://localhost", "ws://0.0.0.0"} {
			if strings.Contains(text, hardcoded) {
				t.Fatalf("browser script %s hardcodes browser endpoint %q", scriptPath, hardcoded)
			}
		}
	}

	// /bin/opencode-shell must nice foreground, nested, and background children.
	foregroundOut, foregroundErr := runMounted("/bin/opencode-shell", "-c", "cat /proc/self/stat")
	if foregroundErr != nil {
		t.Fatalf("foreground opencode-shell failed (err=%v): %s", foregroundErr, foregroundOut)
	}
	if nice := parseNiceFromStat(t, foregroundOut); nice != 19 {
		t.Fatalf("foreground child nice = %d, want 19: %s", nice, foregroundOut)
	}
	nestedOut, nestedErr := runMounted("/bin/opencode-shell", "-c", `sh -c 'cat /proc/self/stat'`)
	if nestedErr != nil {
		t.Fatalf("nested opencode-shell failed (err=%v): %s", nestedErr, nestedOut)
	}
	if nice := parseNiceFromStat(t, nestedOut); nice != 19 {
		t.Fatalf("nested child nice = %d, want 19: %s", nice, nestedOut)
	}
	backgroundOut, backgroundErr := runMounted("/bin/opencode-shell", "-c", "cat /proc/self/stat & wait")
	if backgroundErr != nil {
		t.Fatalf("background opencode-shell failed (err=%v): %s", backgroundErr, backgroundOut)
	}
	if nice := parseNiceFromStat(t, backgroundOut); nice != 19 {
		t.Fatalf("background child nice = %d, want 19: %s", nice, backgroundOut)
	}

	// Explicit override 0 is accepted and, as implemented, skips setpriority
	// rather than forcing a priority, so it preserves the inherited nice. Raise
	// the inherited nice by at least one level (BusyBox nice is relative) so a
	// regression that calls setpriority(..., 0) cannot pass by matching 0.
	inheritedOut, inheritedErr := runMounted("/bin/nice", "-n", "1", "/bin/bash", "-c", "cat /proc/self/stat")
	if inheritedErr != nil {
		t.Fatalf("baseline priority probe failed (err=%v): %s", inheritedErr, inheritedOut)
	}
	inheritedNice := parseNiceFromStat(t, inheritedOut)
	if inheritedNice == 0 {
		t.Fatalf("baseline nice = 0, want a non-zero inherited priority: %s", inheritedOut)
	}
	zeroOut, zeroErr := runMounted("--setenv", "OPENCODE_BASH_NICE", "0",
		"/bin/nice", "-n", "1", "/bin/opencode-shell", "-c", "cat /proc/self/stat")
	if zeroErr != nil {
		t.Fatalf("opencode-shell with OPENCODE_BASH_NICE=0 failed (err=%v): %s", zeroErr, zeroOut)
	}
	if nice := parseNiceFromStat(t, zeroOut); nice != inheritedNice {
		t.Fatalf("OPENCODE_BASH_NICE=0 child nice = %d, want inherited %d: %s", nice, inheritedNice, zeroOut)
	}
	invalidOut, invalidErr := runMounted("--setenv", "OPENCODE_BASH_NICE", "not-a-number",
		"/bin/opencode-shell", "-c", "true")
	if invalidErr == nil {
		t.Fatalf("invalid OPENCODE_BASH_NICE unexpectedly succeeded: %s", invalidOut)
	}
	var exitErr *exec.ExitError
	if !errors.As(invalidErr, &exitErr) || exitErr.ExitCode() != 2 {
		t.Fatalf("invalid OPENCODE_BASH_NICE exit = %v, want exit 2 (output=%s)", invalidErr, invalidOut)
	}
	if !strings.Contains(invalidOut, "invalid OPENCODE_BASH_NICE") {
		t.Fatalf("invalid OPENCODE_BASH_NICE did not explain the failure: %s", invalidOut)
	}

	// /bin/browse must execute inside the mounted rootfs with its pinned version.
	browseVersionOut, browseVersionErr := runMounted("/bin/browse", "--version")
	if got := strings.TrimSpace(browseVersionOut); got != "0.5.2" {
		t.Fatalf("/bin/browse --version in mounted rootfs = %q, want 0.5.2 (err=%v)", got, browseVersionErr)
	}

	// /bin/bun must run Bun without the caller setting BUN_BE_BUN.
	bunOut, bunErr := runMounted("/bin/bun", "--version")
	if bunErr != nil || !strings.HasPrefix(strings.TrimSpace(bunOut), "1.") {
		t.Fatalf("/bin/bun --version failed without BUN_BE_BUN (err=%v): %s", bunErr, bunOut)
	}

	// MCP bundle initializes from the mounted config path with no Node on PATH.
	initializeRequest := `{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"mount-test","version":"1.0"}}}` + "\n"
	ctx, cancel := context.WithTimeout(context.Background(), 30*time.Second)
	defer cancel()
	mcpCmd := exec.CommandContext(ctx, bwrap, mountedArgs(root,
		"--unshare-net",
		"--setenv", "PATH", "/nonexistent",
		"--setenv", "HOME", "/tmp",
		"/bin/bun", "/config/opencode/mcp/brave-search/index.js")...)
	mcpCmd.Stdin = strings.NewReader(initializeRequest)
	mcpRaw, mcpErr := mcpCmd.CombinedOutput()
	if ctx.Err() == context.DeadlineExceeded {
		t.Fatalf("mounted MCP initialize timed out: %s", mcpRaw)
	}
	if mcpErr != nil {
		t.Fatalf("mounted MCP initialize failed (err=%v): %s", mcpErr, mcpRaw)
	}
	if !strings.Contains(string(mcpRaw), "brave-search-mcp-server") || !strings.Contains(string(mcpRaw), "2.2.0") {
		t.Fatalf("mounted MCP initialize response is wrong: %s", mcpRaw)
	}

	// python3 symlink, site-packages, and yt-dlp work from the mounted rootfs.
	pythonOut, pythonErr := runMounted("/usr/bin/python3", "--version")
	if pythonErr != nil || !strings.Contains(pythonOut, "Python 3.15") {
		t.Fatalf("/usr/bin/python3 failed in mounted rootfs (err=%v): %s", pythonErr, pythonOut)
	}
	ytdlpImportOut, ytdlpImportErr := runMounted("--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/python3", "-c", `import yt_dlp; print(yt_dlp.__file__)`)
	if ytdlpImportErr != nil || !strings.Contains(ytdlpImportOut, "/usr/lib/python3.15/site-packages/yt_dlp/__init__.py") {
		t.Fatalf("yt_dlp import failed in mounted rootfs (err=%v): %s", ytdlpImportErr, ytdlpImportOut)
	}
	ytdlpOut, ytdlpErr := runMounted("--setenv", "PYTHONDONTWRITEBYTECODE", "1",
		"/usr/bin/yt-dlp", "--version")
	if ytdlpErr != nil || strings.TrimSpace(ytdlpOut) != "2026.12.12" {
		t.Fatalf("/usr/bin/yt-dlp --version failed in mounted rootfs (err=%v): %s", ytdlpErr, ytdlpOut)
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
		"/usr/bin/python3.15", "/config/opencode/plugins/count-deepseek-tokens/count_tokens.py")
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
