# OpenCode configuration migration

Date: 2026-12-18
Repository: `/var/lib/opencode/dev/harness` (branch `main`, Bazel 9.3.3, bzlmod-only, linux/aarch64)
Scope: Phases 01–08 of the Harness OpenCode follow-up plan — moving the
operator's global OpenCode configuration into the versioned Harness deployment
image, config tree, systemd units, and deploy pipeline.

No secret values from the global configuration are copied into this repository
or this document. Credentials are referenced only by environment/credential key
name.

## Global configuration inventory (reference only)

Source location on the operator host:
`/var/lib/opencode/.config/opencode/`. The inventory below is read-only
reference for the migration matrix; the host configuration is not modified by
this repository.

| Area | Global setting |
| --- | --- |
| Top-level config | `opencode.jsonc`: `$schema`, default model, `permission` map, `subagent_depth: 2`, `skills.paths` pointing at the profile skills directory, `lsp`, `provider`, `mcp`, `tools`, `plugin`, `shell`, `disabled_providers` |
| Assistant Agent | `agents/assistant.md`: V1 frontmatter with `permission` map, `color`, `temperature`, `top_p`, `reasoningEffort`; permissive general-purpose body; also `agents/build.md` and `agents/plan.md` |
| Commands | `command/`: `enumerate.md`, `expand.md`, `grill-me.md`, `parallel-implement.md`, `parallel.md` |
| Skills | `skill/`: `ascii-concept-maps`, `bazel-agents`, `dnn-latest`, `engineering-blog-trends`, `grilling`, `parallel-inbox`, `prune-opencode-db`, `save-youtube-playlist`, `stackctl-logs`, `video-search` |
| Profile skills | `profiles/ws/skills/`: `api-contracts-philosophy`, `code-philosophy`, `code-review`, `concurrency-philosophy`, `data-schema-philosophy`, `frontend-philosophy`, `internal-logic-philosophy`, `plan-protocol`, `plan-review`, `testing-philosophy` |
| Permissions | allow external directories/doom loop; deny `question`, `compress`, and `read` of `*.env` / `*.env.*` |
| LSPs | `gopls`, `clangd` (host wrapper under `bin/clangd-wrapper`), `armls`, `pyright`, `bash`, `fish`, `typescript` |
| Providers | `llm` (OpenAI-compatible, host-only base URL, three models), `local` (OpenAI-compatible, host-only base URL, one model), `opencode-go` (`deepseek-v4.1-flash` limits) |
| MCP | `brave-search`: local server launched through `npx -y @brave/brave-search-mcp-server`, enabled, with `BRAVE_API_KEY` set in the host config (value not migrated) |
| Plugins | `@leohenon/opencode-vim-plugin` with Vim options, `file:///var/lib/opencode/dev/opencode-dcp`, `file:///var/lib/opencode/dev/strimserver/tools/opencode-plugin` |
| Shell | host shell script `/var/lib/opencode/.config/opencode/bin/opencode-shell` (nice + ionice + `chrt`, fish for interactive) |
| Other | `tools.brave-search: true`, `disabled_providers: []` |

## Migration matrix

| Item | Decision | Why |
| --- | --- | --- |
| Assistant Agent | Migrated only `agents/assistant.md` to native V2 frontmatter; body preserved | The deployment needs the permissive general-purpose assistant; `build.md` and `plan.md` are not part of the container contract |
| Commands | Omitted all commands (`enumerate`, `expand`, `grill-me`, `parallel-implement`, `parallel`) | No commands were selected for the container; the deployment exposes the Assistant Agent directly |
| Selected skills | Migrated fifteen skills: `api-contracts-philosophy`, `ascii-concept-maps`, `code-philosophy`, `code-review`, `concurrency-philosophy`, `data-schema-philosophy`, `dnn-latest`, `engineering-blog-trends`, `frontend-philosophy`, `grilling`, `internal-logic-philosophy`, `plan-protocol`, `save-youtube-playlist`, `testing-philosophy`, `video-search` | Settled selection covering the Assistant's research, planning, review, media, and design-philosophy workflows |
| Omitted global skills | `prune-opencode-db`, `bazel-agents`, `parallel-inbox`, `stackctl-logs` | Excluded by the settled selection; these depend on host-local tooling/state (OpenCode DB maintenance, this Bazel repository, parallel inbox, stackctl logs) |
| Omitted profile skills | `plan-review` | Excluded by the settled selection; review-workflow skill not shipped to the permissive Assistant container |
| Skill tests/fixtures | Kept under repository `skills/video-search/tests/`, excluded from the runtime deployment archive; `capture_fixtures.sh` omitted entirely | Preserves tests in the repo while keeping the runtime tree small; omitting `capture_fixtures.sh` honors the repository's no-new-`.sh` policy |
| V2 config | Added `core/opencode.jsonc` with `$schema`, default model, `default_agent: "assistant"`, `providers.opencode-go.models.deepseek-v4.1-flash.limit`, ordered `permissions` array, `experimental.subagent_depth: 2`, `skills: ["/config/opencode/skills"]`, `mcp.servers.brave-search`, and `shell: "/bin/opencode-shell"` | Native V2 shape with no V1 keys (`permission`, `tools`, `disabled_providers`) |
| Permissions | V2 ordered rules: broad allow, then deny `question`, deny `read` of `*.env` and `*.env.*`; Assistant adds subagent/tool allows and destructive `shell` denials | Preserves the intent of the global permission map while dropping V1-only actions (`doom_loop`, `compress`, `todowrite`, `worktree_*`) |
| Provider config | Kept only `opencode-go` model limits; omitted `llm` and `local` providers and their host base URLs | Host-only local network endpoints are not portable into the container |
| LSPs | Omitted all host LSP entries and `clangd-wrapper` | Host-only binaries/paths are not part of the runtime image; wiring LSPs would require additional images/toolchains |
| Plugins | Omitted the Vim plugin and host `file://` plugins; container plugins come from the deploy-staged plugin archives | Host file paths do not exist in the container; deploy stages the project's own plugin set |
| MCP | Replaced `npx @brave/brave-search-mcp-server` with pinned single-file bundle at `/config/opencode/mcp/brave-search/index.js`, run by `/bin/bun`, env `BUN_BE_BUN=1` and `BRAVE_API_KEY: "{env:BRAVE_API_KEY}"` | No Node/npm/npx or network needed for MCP initialization; secrets come from the runtime environment |
| Browse MCP | `mcp.servers.browse` is a local server `["/bin/browse", "mcp"]` with `OPENCODE_BROWSER_AUTO_UPDATE=off` and `OPENCODE_BROWSER_PORT=19988`; no remote URL or bearer token is stored in repo config | Option 1 runs a single Browse install inside the OpenCode container. The binary is pinned from npm `@opencode/browse-linux-arm64@0.5.1`, `browse mcp` starts the relay on demand, and the relay reads its own token file under `/data` |
| Shell | Replaced the host shell script with compiled static `/bin/opencode-shell` | Container has `/bin/bash`, not the host's fish/ionice/chrt setup; compiled wrapper enforces nice behavior without a shell script |
| Credentials | Omitted the literal host Brave key and all host auth files from the repository; runtime API keys are supplied via the encrypted `opencode-env` credential and the stable server password via a separate encrypted `opencode-password` credential mounted read-only | No secrets in the archive, config, logs, or docs |
| `disabled_providers`, `tools` | Omitted | V1-only / host-only keys; V2 config uses ordered `permissions` |

## Runtime contract

### OCI images and archive entries

| Image | Tag | Deployment archive entry | Source target |
| --- | --- | --- | --- |
| OpenCode | `harness/opencode:latest` | `opencode-container.tar` | `//core:opencode_image_tar_file` |
| Playwright | `harness/playwright:latest` | `playwright-container.tar` | `//core:playwright_image_tar_file` |

Both images are linux/arm64 scratch rootfs images with no `USER` directive, so
containers run as root (uid 0, gid 0). The separate Playwright image removes
the host browser runtime requirement from the OpenCode image and keeps the
Chromium headless shell and its library/font closure out of OpenCode.

The OpenCode deployment archive
(`//:harness_opencode_arm64_deployment`) also carries `deploy`,
`plugins/index.json`, the five plugin archives, `config/direnv/direnv.toml`,
`config/cortexkit/magic-context.jsonc`, the V2 config/agent/MCP bundle, the
skills runtime tree and shared Playwright client package, `bin/nativelink`,
`bin/nativelink-worker-entrypoint`, `nativelink/config.json5`, all three
systemd units, and `BUILD-INFO.txt`. The
DeepSeek archive remains unchanged.

### OpenCode image layout and mounts

- Binaries: `/bin/opencode` (official prebuilt OpenCode v2.6.7 from the pinned
  release archive in `third_party/opencode/pin.json`; the earlier hermetic
  source build is preserved under `third_party/opencode/source_build/` with
  manual targets and is not in the active image graph), `/bin/bun` (static
  wrapper that sets `BUN_BE_BUN=1` and execs `/bin/opencode`),
  `/bin/opencode-shell` (static Bash wrapper), `/bin/entrypoint`, `/bin/direnv`,
  `/bin/browse` (pinned `@opencode/browse-linux-arm64` v0.5.1 relay/MCP
  binary), `/usr/bin/python3` symlinked to `/usr/bin/python3.15`,
  `/usr/bin/env` (BusyBox applet), and `/usr/bin/yt-dlp`.
- Python: CPython 3.15 runtime with pinned core `yt_dlp` 2026.12.12 at
  `/usr/lib/python3.15/site-packages/yt_dlp`.
- Environment: `HOME=/root`, `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`
  (no Node), `MAGIC_CONTEXT_STORAGE_DIR=/data`, `ORT_DISABLE_TELEMETRY=1`,
  `XDG_DATA_HOME=/data`, `XDG_STATE_HOME=/state`, `XDG_CACHE_HOME=/cache`,
  `XDG_CONFIG_HOME=/config`.
- Staged host trees and mounts (from `systemd/harness-opencode.service`):
  - `/var/lib/opencode/config` → `/config` (read-write rbind), containing
    `opencode/opencode.jsonc`, `opencode/agents/assistant.md`,
    `opencode/mcp/brave-search/index.js`, `opencode/skills/...` (including
    `node_modules/playwright` and `playwright-core`), `browse/config.json`,
    `direnv/direnv.toml`, and `cortexkit/magic-context.jsonc`; OpenCode writes
    `/config/opencode/service.json` there at startup, so this mount must be
    writable; `deploy` (and the unit's `ExecStartPre`) also creates the empty
    `opencode/plugins/` bind-mount destination for the plugin tree.
  - `/var/lib/opencode/plugins` → `/config/opencode/plugins` (read-write
    rbind), containing the deploy-staged plugin directories `current-time`,
    `direnv`, `no-bash-contract`, `count-deepseek-tokens`, `magic-context`.
  - `/var/lib/opencode/dev` → `/root/dev` (read-write rbind), exposing the
    operator's local development tree.
  - `/var/lib/opencode/data` → `/data`, `/var/lib/opencode/state` → `/state`,
    `/var/lib/opencode/cache` → `/cache` (read-write rbind). Browse persists
    its generated relay token at `/var/lib/opencode/data/browse/relay-token`
    (in-container `/data/browse/relay-token`), pairing codes at
    `/var/lib/opencode/state/browse/pairing-codes.json` (in-container
    `/state/browse/pairing-codes.json`), and reads its relay hostname config
    from `/var/lib/opencode/config/browse/config.json` (in-container
    `/config/browse/config.json`).
  - `${CREDENTIALS_DIRECTORY}/opencode-password` → `/run/opencode-password`
    (read-only single-file bind mount, `options=rbind:ro`), the decrypted stable
    server password credential; only that file is mounted, not the credential
    directory.
- The entrypoint reads `OPENCODE_PASSWORD_FILE` when set, trims exactly one
  trailing newline, and sets `OPENCODE_PASSWORD`, failing closed without
  launching `/bin/opencode` on missing, unreadable, non-regular, empty,
  oversized, malformed, or conflicting configuration. It then seeds
  `/data/models/.pooling-metadata/<sha256>/resolution.json` and links
  `/data/models/Xenova/all-MiniLM-L6-v2` to the mounted magic-context model,
  exports the cgroup CPU limit as `MAGIC_CONTEXT_INTRA_OP_THREADS`, and writes
  `/root/.bazelrc.remote` when `NATIVELINK_HOST` and `NATIVELINK_PORT` are set
  (`NATIVELINK_SCHEME` defaults to `grpc`).

### Playwright image runtime

- Entrypoint: `/bin/bun /opt/playwright/node_modules/playwright/cli.js run-server --host 127.0.0.1 --path /`;
  the Playwright systemd unit names the full command explicitly and supplies
  `--host ${PLAYWRIGHT_HOST} --port ${PLAYWRIGHT_PORT} --path /`.
- Playwright 1.65.1 client package at `/opt/playwright/node_modules/playwright`
  and `playwright-core`; pinned Chrome for Testing `chromium-headless-shell`
  revision 1255 (`159.0.8154.6`) at
  `/opt/playwright/browsers/chromium_headless_shell-1255` with
  `PLAYWRIGHT_BROWSERS_PATH=/opt/playwright/browsers`.
- Self-contained glibc userland, Debian bookworm arm64 shared-library closure,
  DejaVu core fonts, and CA certificates; no Node binary, host browser cache,
  or runtime download.

### Browser endpoint and environment contract

- `systemd/harness-playwright.service` is the single source for the browser
  bind address/port: `PLAYWRIGHT_HOST=127.0.0.1`, `PLAYWRIGHT_PORT=3000`, and
  the `run-server --host ${PLAYWRIGHT_HOST} --port ${PLAYWRIGHT_PORT}`
  arguments.
- `systemd/harness-opencode.service` supplies
  `PLAYWRIGHT_WS_ENDPOINT=ws://127.0.0.1:3000/` to the OpenCode container.
- Browser skill scripts (`video-search/scripts/browse.mjs`,
  `dnn-latest/scripts/collect.mjs`,
  `engineering-blog-trends/scripts/collect.mjs`) read only
  `PLAYWRIGHT_WS_ENDPOINT` and call `chromium.connect(endpoint)` when it is
  set; no skill script hardcodes a host or port. When unset they retain the
  local `chromium.launch({ headless: true })` path for development/tests.
- `systemd/harness-opencode.service` also supplies `OPENCODE_PORT=4096`
  (override with a systemd drop-in) and runs
  `/bin/entrypoint serve --hostname 127.0.0.1 --port ${OPENCODE_PORT}`. It
  forwards `OPENCODE_DISABLE_AUTOUPDATE=1`,
  `OPENCODE_EXPERIMENTAL_CODE_MODE=1`,
  `OPENCODE_PASSWORD_FILE=/run/opencode-password`, `NATIVELINK_HOST=127.0.0.1`,
  `NATIVELINK_PORT=50051`, and `NATIVELINK_SCHEME=grpc`; it starts after and
  wants `harness-nativelink.service`. The unit no longer sets or forwards
  `OPENCODE_AUTH`. `ctr run` uses `--net-host` for both container units.

### NativeLink host service

`deploy/nativelink/config.json5` is staged to `/etc/nativelink/config.json5`
and the pinned NativeLink `v1.9.3` binary is staged to
`/usr/local/bin/nativelink` by `deploy`. The local worker's `entrypoint` is
`/usr/local/bin/nativelink-worker-entrypoint`, staged from the static C
wrapper `core/nativelink_worker_entrypoint.c`; it applies nice `+10` with
`setpriority` before execing the action command, so action subprocesses and
their descendants inherit the positive nice value while the server stays at
its default priority. `systemd/harness-nativelink.service` runs
`/usr/local/bin/nativelink /etc/nativelink/config.json5` on the host with
`StateDirectory=nativelink`, `Restart=always`, and `OOMPolicy=continue`. It
listens only on
`127.0.0.1:50051` for CAS/AC/execution/capabilities/bytestream (instances ``
and `main`) and `127.0.0.1:50061` for worker API/admin/health; CAS and AC
data and work directories live under `/var/lib/nativelink`.

### systemd units and operator takeover

Staged by `deploy` into `--systemd-dir` (default `/etc/systemd/system`):
`harness-nativelink.service`, `harness-opencode.service`, and
`harness-playwright.service`. The container units use `ctr`
container names fixed to `harness-opencode` / `harness-playwright` with
pre-start cleanup and `Restart=always`. `harness-opencode.service` depends on
`harness-playwright.service` and loads the encrypted `opencode-env` credential
via
`LoadCredentialEncrypted=opencode-env:/etc/opencode/credentials/opencode.env.cred`
and the encrypted stable password via
`LoadCredentialEncrypted=opencode-password:/etc/opencode/credentials/opencode-password.cred`.
Only the decrypted password file is bind-mounted into the container, read-only
at `/run/opencode-password`.

`deploy` never invokes `systemctl`. After staging it prints operator guidance
for only the units staged in that run:

```text
==== operator guidance: systemd units ====
deploy does not run systemctl; load and start the staged units with:
  sudo systemctl daemon-reload && sudo systemctl enable --now harness-nativelink.service && sudo systemctl enable --now harness-opencode.service && sudo systemctl enable --now harness-playwright.service
```

The pre-existing host `opencode-serve.service` unit is not modified or
disabled by this repository; if both are enabled, the operator decides how to
stop/disable the old unit before enabling the Harness units.

## Auth and secrets contract

- Runtime database: the container sets `XDG_DATA_HOME=/data`, so OpenCode
  resolves its SQLite database at `/data/opencode/opencode.db`. To preserve
  existing sessions/providers, the operator may copy an existing host
  `opencode.db` to `/var/lib/opencode/data/opencode/opencode.db` (the host
  bind mount for `/data`) before starting the unit.
- Legacy auth: an existing legacy `auth.json` can be placed at
  `/var/lib/opencode/data/opencode/auth.json` (resolved in-container as
  `/data/opencode/auth.json`) for import. Neither file is shipped in the
  repository, archive, or deploy config.
- `OPENCODE_API_KEY` (optional), `OPENCODE_CORS` (optional), and
  `BRAVE_API_KEY` are read from the environment of the `deploy` process (the
  `brave-search` check requires a non-empty `BRAVE_API_KEY`; optional keys are
  included when present). `deploy` writes them to a private mode-0700
  temporary directory as a mode-0600 plaintext env file, then runs:
  `systemd-creds encrypt --with-key=host --name=opencode-env INPUT OUTPUT`
  to produce `--credential-file` (default
  `/etc/opencode/credentials/opencode.env.cred`, mode `0600`, directory mode
  `0700`). The plaintext temp file is deleted immediately; secret values are
  never logged, written into `config/`/the archive, or printed.
- The OpenCode unit passes the decrypted file to `ctr run --env-file
  ${CREDENTIALS_DIRECTORY}/opencode-env`. The Brave MCP server receives
  `BRAVE_API_KEY` from the container environment through
  `{env:BRAVE_API_KEY}` in `opencode.jsonc`. When optional `OPENCODE_CORS` is
  set, `/bin/entrypoint` validates its comma-separated bare HTTP(S) origins and
  appends `--cors <origin>` for each to the `opencode serve` command; empty,
  malformed, or oversized origin lists fail closed before exec, while unset or
  non-`serve` invocations leave the command unchanged.
- The server password is provisioned separately from `opencode-env` because
  `deploy` rewrites `opencode.env.cred` on every run from
  `BRAVE_API_KEY`/`OPENCODE_API_KEY`/`OPENCODE_CORS`. `deploy` manages
  `--password-credential-file` (default
  `/etc/opencode/credentials/opencode-password.cred`, credential name
  `opencode-password`): a missing file is created from 32 OS-CSPRNG bytes
  encoded as 64 lowercase hex characters, an existing file is left untouched
  and never decrypted on ordinary deploys, and `--rotate-password` generates
  and atomically replaces it. The plaintext temp file is mode `0600` in a
  mode-`0700` private temp directory and is deleted on every path; secret
  values are never logged.
- `systemd/harness-opencode.service` loads the encrypted password credential
  with
  `LoadCredentialEncrypted=opencode-password:/etc/opencode/credentials/opencode-password.cred`,
  bind-mounts only `${CREDENTIALS_DIRECTORY}/opencode-password` read-only at
  `/run/opencode-password` (`--mount type=bind,src=...,dst=/run/opencode-password,options=rbind:ro`),
  and passes `--env OPENCODE_PASSWORD_FILE=/run/opencode-password`. The
  prebuilt v2.6.7 server always requires a server password; `OPENCODE_AUTH` is
  no longer an active Harness OpenCode setting.
- `/bin/entrypoint` reads `OPENCODE_PASSWORD_FILE`, trims exactly one trailing
  newline, sets `OPENCODE_PASSWORD`, and fails closed (exit code `1` without
  launching `/bin/opencode`) on an open/stat/read failure, non-regular, empty,
  or oversized file, embedded `\r`/`\n`/NUL after trimming, or a conflict with
  an existing non-empty `OPENCODE_PASSWORD`. An unset or empty
  `OPENCODE_PASSWORD_FILE` is a no-op. Diagnostics are fixed messages that
  never include the file contents or password.
- All server routes use HTTP Basic auth with username `opencode`: missing or
  wrong credentials receive `401` and valid `opencode:<password>` credentials
  receive `200`. Loopback binding (`127.0.0.1:4096`) and `ctr run --net-host`
  are not a security boundary; any host-local process can reach the server
  with full agent/tool access, so restrict host access at the OS/network
  layer.
- Rotation requires a service restart: after `deploy --rotate-password`, run
  `systemctl restart harness-opencode.service` (with `systemctl daemon-reload`
  first if the unit changed) so systemd decrypts the new credential and the
  container receives the new password. Ordinary deploys preserve the same
  password across restarts. Browsers should store the stable password in their
  password manager; local CLI users export `OPENCODE_PASSWORD` (or supply
  `opencode:<password>` credentials) themselves. Harness does not provision
  client-side secrets. The operator can decrypt the host credential when
  needed with
  `systemd-creds decrypt --with-key=host --name=opencode-password /etc/opencode/credentials/opencode-password.cred -`.
- `deploy` never runs `systemctl`; the operator loads/starts the staged units
  using the printed guidance.

## Bash nice behavior

`/bin/opencode-shell` is a static C wrapper that applies
`setpriority(PRIO_PROCESS, 0, nice)` before `execve("/bin/bash", ...)`:

- Default nice is 19 when `OPENCODE_BASH_NICE` is unset or empty.
- `OPENCODE_BASH_NICE` accepts an integer `0..19`; `0` skips `setpriority` and
  preserves the inherited priority.
- Any non-integer, out-of-range, or otherwise invalid value fails closed with
  an explanatory stderr message and exit code `2`. A failing `setpriority`
  exits `1`.
- The mounted integration test proves nice 19 for foreground, nested, and
  background children, inherited priority for `OPENCODE_BASH_NICE=0`, and the
  fail-closed exit for an invalid override.

## Python, yt-dlp, Bun, and MCP behavior

- `/usr/bin/python3` is a symlink to `/usr/bin/python3.15`; migrated skill
  docs/shebangs use unversioned `python3` and `video-search` accepts Python
  3.10+.
- `/usr/bin/yt-dlp` (launcher with `#!/usr/bin/python3`) runs pinned core
  `yt-dlp` 2026.12.12 from global site-packages. yt-dlp discovers `/bin/bun`
  from `PATH` as its JavaScript runtime; no Node is packaged.
- `/bin/bun` sets `BUN_BE_BUN=1` and execs `/bin/opencode`, so Bun runs
  without the caller setting `BUN_BE_BUN`.
- `/config/opencode/mcp/brave-search/index.js` is a Bazel-built single-file
  ESM bundle of `@brave/brave-search-mcp-server@2.2.0` (pinned source
  closure, no committed bundle). It initializes under `/bin/bun` with no Node
  binary on `PATH` and no network access for the `initialize` request.
- `/bin/browse` is the pinned `@opencode/browse-linux-arm64@0.5.1` native
  linux-arm64 binary (archive sha256
  `88bb50c73d80fe380b2730d3aa42b1707e8c7f85e27a7d165c5fde2cf98f5ea3`, binary
  sha256
  `7b76fe774d8798b5aad465d01f2b43e48d8c21d6bba4cd7d56bef55070a6b442`), run as
  the local MCP server `["/bin/browse", "mcp"]`. The `browse` MCP entry sets
  `OPENCODE_BROWSER_AUTO_UPDATE=off` and `OPENCODE_BROWSER_PORT=19988`; it has
  no remote URL or bearer token. `browse mcp` starts the relay on demand on
  loopback/port `19988`.

## Browse remote-browser mode

- `core/browse_config.json` is staged by `deploy` to
  `config/browse/config.json` under the existing `/config` mount and contains
  `{"hostname": "0.0.0.0"}`. This is the baked equivalent of
  `browse set hostname 0.0.0.0`: the relay's extension WebSocket link listens
  on all interfaces so the host/external browser extension can reach it, while
  the relay's HTTP API remains bound to `127.0.0.1` only.
- The OpenCode unit uses `ctr run --net-host`, so the container relay's
  listening port `19988` is already exposed on the host with no additional
  `--publish` mount or port mapping. If the browser extension runs on another
  computer, allow TCP `19988` to the host at the OS/network firewall and use a
  trusted encrypted network (for example Tailscale or WireGuard); Browse's
  extension connection is not encrypted by Browse itself.
- `deploy` does not create a relay token. It is generated at runtime under the
  existing `/data` mount at `/data/browse/relay-token` (host
  `/var/lib/opencode/data/browse/relay-token`), readable by the container root
  user. `browse mcp` and the CLI read it automatically; no token is stored in
  the repository, config, archive, or logs.
- Pairing persists under the existing `/state` mount at
  `/state/browse/pairing-codes.json` (host
  `/var/lib/opencode/state/browse/pairing-codes.json`). After starting the
  container, print a one-time pairing code from inside the container with
  `ctr task exec --exec-id browse-pair harness-opencode /bin/browse pair` (or
  `browse pair` through an equivalent container exec), then in the browser
  extension choose **Connect an agent on another computer** and enter the host
  address with port `19988` and the pairing code. The code works once within
  10 minutes. Re-running `browse pair --list` inside the container lists paired
  browsers; `browse pair --revoke <browser>` unpairs one.
- No external Browse relay, relay bearer-token workaround, or host-side Browse
  binary is used. The old remote MCP URL approach (which pointed at the relay's
  private REST API rather than its MCP surface) is discarded.

## Deploy preflight checks and remediation

`deploy` registers and runs these checks (sorted by id) after staging:

| Check | Requirement | Failure/remediation |
| --- | --- | --- |
| `brave-search` | `BRAVE_API_KEY` is set and non-empty in the deploy environment | Reports `BRAVE_API_KEY is not set` |
| `containerd` | `containerd --version` >= `2.1.9` and `ctr --version` produces output | Reports detected/required version or missing binary |
| `images` | `opencode-container.tar` and `playwright-container.tar` are regular files in the deployment root; sequential `ctr images import <archive>` (600s per-archive timeout); then resolve the stored normalized reference from `ctr images ls -q` and create/verify the literal short alias with `ctr images tag --local --skip-reference-check --force` (portable `ctr images tag --force` fallback) | Reports missing/non-file archive, archive path, command, exit status, and captured stdout/stderr (or spawn/timeout reason); reports missing stored ref, tag failure, or missing literal short alias after verification |
| `playwright` | Post-import verification: `ctr images ls -q` contains `harness/opencode:latest` and `harness/playwright:latest`; then a bounded `ctr run --rm --net-host harness/playwright:latest <unique-name> /bin/bun -e <chromium smoke>` succeeds and prints `PLAYWRIGHT_SMOKE_OK` | Missing tags after import fail distinctly with instructions to verify with `ctr images ls -q` and inspect the `images` check output/errors; a failed/timed-out browser smoke test reports the smoke failure separately and does not imply a missing image. Image-list timeout 30s; smoke timeout 120s |

## Verification commands

```sh
bazel build //:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment //deploy:deploy
bazel test //deploy:deploy_test --nocache_test_results
bazel test //core:opencode_mount_test //core:opencode_image_test //core:opencode_deployment_auth_test //core:playwright_image_test --nocache_test_results
bazel test //third_party/brave-search-mcp:runtime_test //third_party:third_party_verification --nocache_test_results
bazel test //tools/lint/starlark:no_comments //tools/lint:no_sh --nocache_test_results
tar -tzf bazel-bin/harness-opencode-arm64-deployment.tar.gz
git diff --check
```

## Known limitations and omissions

- Global commands, the two non-Assistant agents, LSPs, host-only providers,
  host `file://` plugins, Vim plugin, and the five omitted skills are out of
  scope and not shipped.
- `video-search/tests/capture_fixtures.sh` was intentionally not copied to
  honor the no-new-`.sh` policy; the remaining Python/JS tests and fixtures are
  kept in the repository.
- The global shell script's ionice/chrt layers and interactive fish behavior
  are not replicated; the container wrapper only applies nice and execs Bash.
- A separate Playwright server image is required at runtime (the OpenCode
  image no longer launches a browser locally); the host no longer needs a
  Playwright browser runtime because Chromium and its libraries are baked into
  `harness/playwright:latest`.
- Active OpenCode is the official prebuilt `opencode v2.6.7` linux-arm64
  release archive pinned in `third_party/opencode/pin.json` (archive sha256
  `503b9673ef2d38ff0ac9253388b9eb51a239d7d11af2fc8388d9872e0a67bba2`, extracted
  binary sha256
  `d5eb9afd279ce040003a899e31dbd872a8cd8c48af4310d259f771623f461712`), which
  embeds the upstream Rune Web UI. The earlier hermetic source build is
  preserved under `third_party/opencode/source_build/` with `manual` targets;
  its notes cover the source-only build, headless `--skip-web-ui` limitation,
  missing embedded ripgrep fallback, and historical `OPENCODE_AUTH` /
  `serve --no-auth` toggle. That toggle is not part of the prebuilt binary and
  is not an active Harness OpenCode feature; the prebuilt server always
  requires or generates a server password. Bun compile in the preserved source
  build embeds scratch-root module paths, so that binary is not bit-identical
  across scratch roots (matching upstream behavior).
- Deploy preflight needs a real containerd/`ctr` on the host for the image
  checks and smoke test; unit tests use fake shims and never require real
  containerd. Deploy imports `opencode-container.tar` and
  `playwright-container.tar` itself in the `images` check before the
  `playwright` check runs.
- Real host preflight/startup, host `opencode.db`/auth seeding, and the final
  release commit/tag/push/publish belong to the operator/final phase; this
  document and the repository do not run them.
