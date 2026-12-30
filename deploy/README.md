# deploy

Deployment manifests, packaging assets, and the `deploy` binary live here.
There are two parallel deployment archives: the OpenCode deployment archive
(`//:harness_opencode_arm64_deployment`) and the DeepSeek harness deployment
archive (`//:harness_deepseek_arm64_deployment`). `deploy` stages per-plugin
archives, deployment config, and systemd units from an extracted OpenCode
deployment archive onto host directories, creates the encrypted credential
file, and prints systemctl takeover guidance; that archive carries everything
needed to do that.

## Release tar layouts

### OpenCode deployment archive

`//:harness_opencode_arm64_deployment` (`harness-opencode-arm64-deployment.tar.gz`)
contains:

| Entry | Mode | Purpose |
| --- | --- | --- |
| `deploy` | `0755` | Staging executable |
| `bin/nativelink` | `0555` | Pinned NativeLink server binary |
| `bin/nativelink-worker-entrypoint` | `0555` | NativeLink worker entrypoint setting nice +10 before exec |
| `nativelink/config.json5` | `0644` | NativeLink host configuration |
| `plugins/index.json` | `0644` | Plugin index (name, archive, sha256, relative paths) |
| `plugins/current-time.tar.gz` | `0644` | Plugin archive |
| `plugins/direnv.tar.gz` | `0644` | Plugin archive |
| `plugins/no-bash-contract.tar.gz` | `0644` | Plugin archive |
| `plugins/count-deepseek-tokens.tar.gz` | `0644` | Plugin archive |
| `plugins/magic-context.tar.gz` | `0644` | Plugin archive (includes model and onnxruntime-node) |
| `config/browse/config.json` | `0644` | Browse relay config with hostname `0.0.0.0` (source `core/browse_config.json`) |
| `config/direnv/direnv.toml` | `0644` | Direnv config (source `core/direnv.toml`) |
| `config/cortexkit/magic-context.jsonc` | `0644` | Magic Context config |
| `config/opencode/opencode.jsonc` | `0644` | V2 OpenCode config (source `core/opencode.jsonc`) |
| `config/opencode/agents/minimal.md` | `0644` | Minimal-access Agent definition |
| `config/opencode/agents/maximal.md` | `0644` | Maximal-access Agent definition |
| `config/opencode/philosophy.md` | `0644` | Mandatory code-philosophy instructions (source `core/philosophy.md`) |
| `config/opencode/mcp/brave-search/index.js` | `0644` | Bazel-built single-file Brave MCP bundle |
| `config/opencode/skills/...` | `0644` | Selected skill runtime files (tests/fixtures excluded) and shared `node_modules/playwright*` |
| `systemd/harness-dashboard.service` | `0644` | Magic Context dashboard container systemd unit |
| `systemd/harness-nativelink.service` | `0644` | NativeLink host service unit |
| `systemd/harness-opencode.service` | `0644` | OpenCode container systemd unit |
| `opencode-container.tar` | `0644` | The OpenCode OCI image tarball (`harness/opencode:latest`) |
| `dashboard-container.tar` | `0644` | The Magic Context dashboard OCI image tarball (`harness/dashboard:latest`) |
| `BUILD-INFO.txt` | `0644` | Build provenance metadata |

### DeepSeek harness deployment archive

`//:harness_deepseek_arm64_deployment` (`harness-deepseek-arm64-deployment.tar.gz`)
contains:

| Entry | Mode | Purpose |
| --- | --- | --- |
| `deepseek-harness-container.tar` | `0644` | The DeepSeek Harness OCI image tarball |
| `BUILD-INFO.txt` | `0644` | Build provenance metadata |

This archive is intentionally minimal for now: it contains no `deploy` binary,
plugins, config, or OpenCode image. Productionizing the DeepSeek harness
deployment is separate follow-up work.

Each plugin archive is root-relative: entries such as `index.ts` sit at the
archive root with no top-level directory and no deployment config mixed in.
Plugin entrypoints are named `index.ts` (not `<plugin-name>.ts`). The plugin
index records the deployed archive names (`current-time.tar.gz`, etc.), each
archive's sha256, and its exact file path list.

## Host paths and CLI

`deploy` defaults to:

| Path | Default | Flag |
| --- | --- | --- |
| Deployment root | directory of the running binary, then cwd | `--deployment-root <PATH>` |
| Plugin directory | `/var/lib/opencode/plugins` | `--plugin-dir <PATH>` |
| Config directory | `/var/lib/opencode/config` | `--config-dir <PATH>` |
| Data directory | `/var/lib/opencode/data` | `--data-dir <PATH>` |
| systemd unit directory | `/etc/systemd/system` | `--systemd-dir <PATH>` |
| Binary install directory | `/usr/local/bin` | `--bin-dir <PATH>` |
| NativeLink config directory | `/etc/nativelink` | `--nativelink-dir <PATH>` |
| Encrypted credential file | `/etc/opencode/credentials/opencode.env.cred` | `--credential-file <PATH>` |
| Encrypted password credential file | `/etc/opencode/credentials/opencode-password.cred` | `--password-credential-file <PATH>` |

Additional flags:

- `--rotate-password` — generate and replace the password credential
  instead of reusing an existing file (default: preserve existing credential).
- `--systemd-creds <PATH>` — `systemd-creds` executable (default
  `systemd-creds` on `PATH`).
- `--log-level <LEVEL>` — `trace`, `debug`, `info`, `warn`, `error` (default
  `info`; fallback `DEPLOY_LOG_LEVEL`; the CLI wins over the env var).
- `--merge-tool <TEMPLATE>` — merge command template using `{old}`,
  `{merged}`, and `{new}` (fallback `DEPLOY_MERGE_TOOL`).
- `--help` / `-h` — print usage.

## Deploy behaviour

1. Creates the plugin, config, and systemd directories if needed and logs
   their canonical paths. The binary and NativeLink config destination
   directories are created when their deployment source subtrees are present.
2. Reads `plugins/index.json` from the deployment root and verifies it:
   rejects malformed JSON, duplicate plugin names, unsafe names or relative
   paths, missing archives, archives escaping the plugin directory, sha256
   mismatches, and `.tar.gz` archives present in `plugins/` but absent from the
   index.
3. Extracts each plugin archive into a temporary staging tree, rejecting
   absolute/parent-traversal entries, unsafe symlink targets/targets escaping
   the archive root, and unsupported tar entry types. The extracted file list
   must exactly match the index's `paths` list.
4. Stages plugin files under `<plugin-dir>/<name>/`, the deployment `config/`
   subtree under `<config-dir>/`, `bin/` under `<bin-dir>/`, `nativelink/`
   under `<nativelink-dir>/`, and the deployment `systemd/` subtree under
   `<systemd-dir>/` (missing `config/`, `bin/`, `nativelink/`, or `systemd/`
   is skipped; a non-directory subtree fails). When the deployment config
   contains `config/opencode/`, deploy also creates
   `<config-dir>/opencode/plugins/` as the bind-mount destination for the
   plugin tree under the `/config` mount.
5. Resolves any text conflicts interactively (see below), then applies the
   staged files/symlinks, preserving file modes. Text conflicts in the systemd
   subtree follow the same merge contract.
6. Runs the registered deploy checks after staging, sorted by id:
   `brave-search` (`BRAVE_API_KEY` set and non-empty), `containerd`
   (version at least the minimum enforced by the check and working `ctr`), `dashboard` (stable dashboard token
   provisioning described below), and `images` (validates that
   `opencode-container.tar` and `dashboard-container.tar` are regular files in
   the deployment root, runs `ctr images import <archive>` for each, then
   resolves each stored normalized reference from `ctr images ls -q` and
   creates/verifies the literal short alias (`harness/opencode:latest` and
   `harness/dashboard:latest`) with `ctr images tag --local
   --skip-reference-check --force`, retrying the portable `ctr images tag
   --force` form when those flags are unsupported). Any failed check fails the
   run.
   The `dashboard` check provisions the stable dashboard token at
   `<data-dir>/dashboard-token` (default
   `/var/lib/opencode/data/dashboard-token`): a missing file is created from
   32 OS-CSPRNG bytes encoded as 64 lowercase hex characters and set to mode
   `0600` (root-owned when run as root). An existing file is validated first
   and preserved unchanged when it is a regular file owned by the running
   user, mode exactly `0600`, with trimmed contents of 32–512 URL-safe chars
   (`A-Z`, `a-z`, `0-9`, `-`, `.`, `_`, `~`). Symlinks, non-regular files,
   wrong ownership or mode, oversized files, and malformed contents fail the
   check without replacing the file; the token value is never logged.
7. Creates the encrypted deploy credential file at `--credential-file` from
   `BRAVE_API_KEY` (required) and optional `OPENCODE_API_KEY` and
   `OPENCODE_CORS` in the deploy environment: writes a private temporary
   plaintext env file, runs
   `systemd-creds encrypt --with-key=host --name=opencode-env INPUT OUTPUT`,
   deletes the plaintext temp file, and sets the credential directory to `0700`
   and file to `0600` (root-owned when run as root). Secret values are never
   logged or written into `config/` or the archive. Failure to find or run
   `systemd-creds` fails the run with remediation (`--systemd-creds <PATH>`).
   `deploy` also manages a separate encrypted password credential at
   `--password-credential-file` (default
   `/etc/opencode/credentials/opencode-password.cred`, name
   `opencode-password`): a missing file is created from 32 OS-random bytes
   encoded as 64 lowercase hex characters, an existing file is left untouched
   and never decrypted on ordinary deploys, and `--rotate-password` generates
   and atomically replaces it. The plaintext temp file is deleted on every
   path and secret values are never logged. `OPENCODE_CORS` is carried in
   `opencode-env` as a comma-separated list of HTTP(S) origins; `/bin/entrypoint`
   appends an explicit `--cors <origin>` for each valid origin before launching
   `/bin/opencode serve`.
8. Prints operator guidance for the staged systemd units as one
   `&&`-joined shell command with `sudo` before every `systemctl`
   (`sudo systemctl daemon-reload`, then one grouped
   `sudo systemctl enable <units>`, then one grouped
   `sudo systemctl restart <units>` over the sorted staged units). `deploy`
   never invokes `systemctl`. Restart applies the staged units, imported images,
   config, and credentials to already-running services: it activates units that
   are not running and briefly interrupts units that are, including active
   OpenCode sessions.

## Merge-tool contract and conflict behaviour

- Existing destination file identical to the source is skipped.
- Type conflicts (symlink vs regular file) fail immediately.
- If either the existing or incoming file looks binary (contains a NUL byte in
  its first 8192 bytes), the destination is overwritten without merge review
  and a warning is logged after all text conflicts have been resolved.
- Otherwise a differing text file is a conflict: `deploy` copies the old and
  new versions to temporary files, seeds `{merged}` from the new version, and
  requires an interactive terminal. A non-terminal stdin fails loudly rather
  than overwriting. The merge command must be configured with
  `--merge-tool`/`DEPLOY_MERGE_TOOL`; otherwise `deploy` probes `nvim` then
  `vim` on `PATH` and runs `<tool> -d {old} {merged} {new}`. The template must
  contain `{old}` and `{new}`; `{merged}` is optional and, when omitted, the
  tool edits `{new}` and that file becomes the result. Only those placeholders
  are accepted, quotes/escapes are tokenized, and the tool must exit 0 and
  leave the result file present. Destination is updated from the result file.

## Logging format

Logs go to stdout, one sanitized line per message:

```text
2026-12-14T21:15:00.123Z harness: <message>
```

Control characters (newlines, tabs, etc.) are escaped (`\n`, `\r`, `\t`,
`\u{..}`). Log level prefixes are not included in the line; verbosity is
controlled by `--log-level`/`DEPLOY_LOG_LEVEL`.

## OpenCode image runtime contract

`//core:opencode_image` is a scratch OCI image (linux/arm64) with no `USER`
directive, so it runs as **root (uid 0, gid 0)**, tagged
`harness/opencode:latest`. `/bin/opencode` (official prebuilt OpenCode
from the pinned `third_party/opencode/pin.json` release archive, stripped with
the pinned LLVM `llvm-strip --strip-all` and verified against the pinned
stripped sha256) and its glibc
userland under `/lib` and `/usr/lib` are root-owned and mode `0555`/`0644`. The
earlier hermetic source build is preserved under
`third_party/opencode/source_build/` with manual targets and is not part of the
active image graph.

The image also provides:

- `/bin/bun` — static C wrapper that sets `BUN_BE_BUN=1` and execs
  `/bin/opencode` with the original arguments, so Bun runs without the caller
  setting `BUN_BE_BUN`.
- `/bin/opencode-shell` — static C wrapper that applies
  `setpriority(PRIO_PROCESS, 0, nice)` before exec'ing `/bin/bash`. Default
  nice is 19; `OPENCODE_BASH_NICE` accepts an integer `0..19` (`0` skips
  `setpriority` and preserves inherited priority); invalid values fail closed
  with an explanatory stderr message and exit code 2; `setpriority` failure
  exits 1.
- `/usr/bin/python3` — symlink to the pinned versioned interpreter
  (`/usr/bin/python3.<minor>`), with the pinned core `yt-dlp` package at the
  pinned Python site-packages path and the `/usr/bin/yt-dlp` launcher
  (`#!/usr/bin/python3`). yt-dlp discovers `/bin/bun`
  on `PATH`; no Node is packaged.
- `/bin/browse` — pinned `@opencode/browse-linux-arm64` native
  linux-arm64 relay/MCP binary, run by OpenCode as local `["/bin/browse",
  "mcp"]`.
- `/bin/direnv` and `/bin/entrypoint`, plus the base rootfs tooling (Bash,
  BusyBox applets, git, jq, yq, file, ssh/scp/sftp, CA certificates).

Plugins and deployment config are not baked into the image. `deploy` stages
them on the host:

- `/var/lib/opencode/plugins/<plugin-name>` (names: `current-time`, `direnv`,
  `no-bash-contract`, `count-deepseek-tokens`, `magic-context`), mounted at
  `/config/opencode/plugins/`.
- `/var/lib/opencode/config`, mounted read-write at `/config`, containing
  `opencode/opencode.jsonc`, `opencode/agents/minimal.md`,
  `opencode/agents/maximal.md`, `opencode/mcp/brave-search/index.js`,
  `opencode/skills/...` (selected skills
  plus shared `node_modules/playwright` and `playwright-core`),
  `browse/config.json`, `direnv/direnv.toml`, `cortexkit/magic-context.jsonc`,
  and the empty
  `opencode/plugins/` destination created by deploy for the plugin bind mount.

`opencode.jsonc` is native V2 shape: `$schema`, default model
`opencode-go/deepseek-v4.1-flash`, default agent `minimal`, disabled built-in
agents `build`, `plan`, `general`, and `explore`, `providers.opencode-go` limits, ordered
`permissions` (broad allow; deny `question` and `read` of `*.env`/`*.env.*`),
`experimental.subagent_depth: 2`, `skills: ["/config/opencode/skills"]`,
`mcp.servers.brave-search` (local command `/bin/bun
/config/opencode/mcp/brave-search/index.js`, env `BUN_BE_BUN=1` and
`BRAVE_API_KEY: "{env:BRAVE_API_KEY}"`), `mcp.servers.browse` (local command
`["/bin/browse", "mcp"]`, env `OPENCODE_BROWSER_AUTO_UPDATE=off` and
`OPENCODE_BROWSER_PORT=19988`; no remote URL or bearer token), and
`shell: "/bin/opencode-shell"`.
It contains no V1 keys (`permission`, `tools`, `disabled_providers`) and no
host-only LSPs/providers/plugins or secrets. The MCP bundle is a Bazel-built
single-file bundle that initializes with no Node/npm/npx and no network.

The entrypoint seeds `/data` before `execve`:
`/data/models/.pooling-metadata/<sha256>/resolution.json` plus
`/data/models/Xenova/all-MiniLM-L6-v2 ->
/config/opencode/plugins/magic-context/models/...`, exports the cgroup CPU
limit as `MAGIC_CONTEXT_INTRA_OP_THREADS`, and writes `/root/.bazelrc.remote`
when `NATIVELINK_HOST` and `NATIVELINK_PORT` are set (`NATIVELINK_SCHEME`
defaults to `grpc`).

The image declares four XDG storage roots, each created mode `0755` at build
time:

| Env | Root | OpenCode resolves |
| --- | --- | --- |
| `XDG_DATA_HOME` | `/data` | `/data/opencode` (plugin state still uses `/data` directly via `MAGIC_CONTEXT_STORAGE_DIR`); Browse writes `/data/browse/relay-token` |
| `XDG_STATE_HOME` | `/state` | `/state/opencode`; Browse writes `/state/browse/pairing-codes.json` |
| `XDG_CACHE_HOME` | `/cache` | `/cache/opencode` |
| `XDG_CONFIG_HOME` | `/config` | `/config/opencode` (discovered `opencode` config subtree and mounted plugins); Browse reads `/config/browse/config.json`; Magic Context config is injected from `/config/cortexkit/magic-context.jsonc` |

`systemd/harness-opencode.service` bind-mounts `/var/lib/opencode/config` →
`/config` (read-write), `/var/lib/opencode/plugins` →
`/config/opencode/plugins` (read-write), `/var/lib/opencode/dev` →
`/root/dev` (read-write), and `/var/lib/opencode/data`,
`/var/lib/opencode/state`, `/var/lib/opencode/cache` → `/data`, `/state`,
`/cache` (read-write), and runs `ctr run --rm --net-host`. It supplies
`OPENCODE_PORT=4096` (override with a systemd drop-in) and runs
`/bin/entrypoint serve --hostname 127.0.0.1 --port ${OPENCODE_PORT}`. The
staged `/config/browse/config.json` sets `"hostname": "0.0.0.0"`, so the
in-container Browse relay's extension link listens on all interfaces at port
`19988` (the OpenCode MCP entry pins `OPENCODE_BROWSER_PORT=19988` and turns
auto-update off); because the unit uses `--net-host`, port `19988` is reachable
from the host/external browser extension while the relay HTTP API stays on
`127.0.0.1`. Pair a browser with
`ctr task exec --exec-id browse-pair harness-opencode /bin/browse pair` and
enter the host address with port `19988` plus the one-time code in the
extension's **Connect an agent on another computer** flow; the relay token and
pairing state persist under the existing `/data/browse` and `/state/browse`
host mounts. Browse's extension connection is not encrypted by Browse; use a
trusted network and firewall TCP `19988` only as needed. It also
supplies `OPENCODE_DISABLE_AUTOUPDATE=1`,
`OPENCODE_EXPERIMENTAL_CODE_MODE=1`,
`MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log`, and
`NATIVELINK_HOST=127.0.0.1`, `NATIVELINK_PORT=50051`,
`NATIVELINK_SCHEME=grpc`. The unit creates `/var/lib/opencode/state/logs`
before start, so the Magic Context log is written to host path
`/var/lib/opencode/state/logs/magic-context.log` (in-container
`/state/logs/magic-context.log`). It loads two encrypted credentials:
`LoadCredentialEncrypted=opencode-env:/etc/opencode/credentials/opencode.env.cred`
is forwarded with `ctr run --env-file ${CREDENTIALS_DIRECTORY}/opencode-env`
(for `BRAVE_API_KEY`/`OPENCODE_API_KEY`/`OPENCODE_CORS`), and
`LoadCredentialEncrypted=opencode-password:/etc/opencode/credentials/opencode-password.cred`
is exposed by bind-mounting only the decrypted
`${CREDENTIALS_DIRECTORY}/opencode-password` file read-only at
`/run/opencode-password` (`--mount type=bind,src=...,dst=/run/opencode-password,options=rbind:ro`)
and passing `--env OPENCODE_PASSWORD_FILE=/run/opencode-password`.

The official prebuilt OpenCode server always requires a server password. On
container start, `/bin/entrypoint` reads `OPENCODE_PASSWORD_FILE`, trims exactly
one trailing newline, sets `OPENCODE_PASSWORD`, and fails closed (exit code 1
without launching `/bin/opencode`) when the configured file is missing,
unreadable, non-regular, empty, oversized, contains embedded `\r`/`\n`/NUL
after trimming, or conflicts with an existing non-empty `OPENCODE_PASSWORD`. An
unset or empty `OPENCODE_PASSWORD_FILE` is a no-op for development use.
Diagnostics are fixed messages that never print file contents or the password.

When `OPENCODE_CORS` is non-empty and the command is `serve`, `/bin/entrypoint`
splits it on commas, trims spaces/tabs, and rejects empty entries, more than
32 origins, oversized values, or origins that are not bare `http://`/`https://`
origin strings (no path, query, fragment, whitespace, or control characters).
Each valid origin is appended to the OpenCode command line as `--cors
<origin>`. An unset/empty value or a non-`serve` invocation leaves the command
unchanged; malformed configuration fails closed with exit code `1` before
launching `/bin/opencode` and emits a fixed diagnostic without echoing the
value. The origin list is optional; for example `OPENCODE_CORS` set to
`https://code.cmposer.cc` lets browser clients served from that origin call
the API while OpenCode's cross-site request guard rejects other browser
origins.

`deploy` creates `--password-credential-file` (default
`/etc/opencode/credentials/opencode-password.cred`, credential name
`opencode-password`) when missing from 32 OS-CSPRNG bytes encoded as 64
lowercase hex characters, and leaves an existing credential untouched on
ordinary deploys. `--rotate-password` generates and atomically replaces it.
Rotation takes effect only on a subsequent service start: after rotating, run
the printed operator guidance, which restarts `harness-opencode.service` (with
`systemctl daemon-reload` first if the unit changed) so systemd decrypts the
new credential and the container receives the new password. Ordinary deploys
preserve the same password across restarts.

All server routes use HTTP Basic auth with username `opencode`: missing or
wrong credentials receive `401` and valid `opencode:<password>` Basic
credentials receive `200`. Browsers should store the stable password in their
password manager, and local CLI users export `OPENCODE_PASSWORD` (or supply
`opencode:<password>` Basic credentials) themselves; Harness does not provision
client-side secrets. If the password is forgotten, the operator can decrypt the
host credential with
`systemd-creds decrypt --with-key=host --name=opencode-password /etc/opencode/credentials/opencode-password.cred -`
or rotate it with `deploy --rotate-password` and apply the printed restart
guidance.
Binding `127.0.0.1:4096` and running `ctr run --net-host` is not a security
boundary; any host-local process can reach the server with the container's
full agent and tool access, so restrict host access at the OS/network layer.

Runtime auth/database files live under `/data/opencode/` (the container path
for `XDG_DATA_HOME=/data`): `/data/opencode/opencode.db` and, for legacy
import, `/data/opencode/auth.json`. They can be seeded from the host bind mount
`/var/lib/opencode/data/opencode/`; they are never shipped in the archive.

With a read-only `/data`, OpenCode still starts but the plugin falls back to its
default model-cache behavior and the offline pooling preflight may contact
Hugging Face. A read-only `/state` or `/cache` degrades the corresponding
OpenCode feature rather than preventing startup. `/config` must be writable:
OpenCode writes `/config/opencode/service.json` at startup, and a read-only
`/config` fails startup with `EROFS`. Running as a non-root user would require
chowning the rootfs and staged trees; that change is not made here.

## Magic Context dashboard image and service

`//core:dashboard_image` is a linux/arm64 scratch OCI image tagged
`harness/dashboard:latest` with no `USER` directive, so it runs as root (uid
0, gid 0). Its rootfs is minimal: `/bin/dashboard` (the serve-only Rust build
from `//third_party/magic-context-dashboard:dashboard`), the static
`/bin/opencode-cli-shim` with `/bin/opencode -> /bin/opencode-cli-shim`,
CA certificates (`/etc/ssl/certs/ca-certificates.crt` and
`/etc/ssl/cert.pem`), `/etc/passwd`, `/etc/group`, and empty writable
directories `/cache`, `/config`, `/data`, `/root`, `/root/dev`, `/run`,
`/state`, and `/tmp`. There is no shell or package manager. Image environment:
`HOME=/root`, `PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin`,
`MAGIC_CONTEXT_STORAGE_DIR=/data`,
`MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log`,
`XDG_DATA_HOME=/data`, `XDG_STATE_HOME=/state`, `XDG_CACHE_HOME=/cache`, and
`XDG_CONFIG_HOME=/config`. The image entrypoint is `["/bin/dashboard"]` with
default command `--serve --host 127.0.0.1 9077`; the systemd unit supplies the
same arguments explicitly.

`systemd/harness-dashboard.service` runs the container with
`ctr run --rm --net-host` as container name `harness-dashboard`, starts after
`network-online.target`, `containerd.service`, and `harness-opencode.service`,
and restarts on failure. It bind-mounts the same host trees the OpenCode unit
uses:

- `/var/lib/opencode/data` → `/data` (read-write rbind), including
  `/var/lib/opencode/data/dashboard-token` at in-container
  `/data/dashboard-token`.
- `/var/lib/opencode/config` → `/config` (read-write rbind).
- `/var/lib/opencode/dev` → `/root/dev` (read-write rbind).
- `/var/lib/opencode/state` → `/state` (read-write rbind), including the
  shared Magic Context log at `/var/lib/opencode/state/logs/magic-context.log`.
- `${CREDENTIALS_DIRECTORY}/opencode-password` → `/run/opencode-password`
  (read-only single-file rbind). The unit loads the same encrypted
  `opencode-password` credential as the OpenCode unit and passes
  `OPENCODE_PASSWORD_FILE=/run/opencode-password`; there is no plaintext
  password environment variable and auth is not disabled.

The unit sets `UnsetEnvironment=SHELL`, supplies `DASHBOARD_PORT=9077`
(override with a systemd drop-in), and passes `MAGIC_CONTEXT_LOG_PATH`. There
is no `OPENCODE_SERVER_PASSWORD` or `OPENCODE_PASSWORD=` in the unit; the
open container password reaches the CLI shim only through
`OPENCODE_PASSWORD_FILE`. `ExecStartPre` creates `/var/lib/opencode/config`,
`/var/lib/opencode/data`, `/var/lib/opencode/dev`,
`/var/lib/opencode/state`, and `/var/lib/opencode/state/logs`.

The dashboard requires a bearer token on API requests and reads the optional
stable token file from `MAGIC_CONTEXT_STORAGE_DIR/dashboard-token` (here
`/data/dashboard-token`). The `dashboard` deploy check provisions that file as
described in Deploy behaviour: 64 lowercase hex characters, root-owned, mode
`0600`, atomic creation when missing, preserved when already valid, and an
error without replacement when invalid. Keeping the token out of the repository,
deployment archive, unit files, and logs means none of them can leak it. If
the file is absent or rejected at runtime, the server falls back to a fresh
per-process random token and prints its URL; the stable file is the only way to
get a bookmarkable URL across restarts. Restart `harness-dashboard.service`
after deploy creates or changes the token (the printed operator guidance
restarts it with the other staged units). Read the token with
`sudo cat /var/lib/opencode/data/dashboard-token` and open the dashboard with
it in the URL fragment:
`https://<dashboard-host>/#token=<token>`. The SPA keeps the token in memory
and strips it from the address bar; the token is not a query parameter.

### Reverse proxy, certificate, and dashboard route

The dashboard server rejects a `Host` other than `loopback:port` and accepts
an `Origin` only when it matches its listener host (`http://127.0.0.1:9077`), so
it is intended to be reached through the existing reverse proxy on host
`127.0.0.1:9077`, not directly exposed. In the proxy's local config, add a
route for the dashboard hostname to the loopback upstream:

```json
{
  "routes": {
    "<dashboard-host>": "http://127.0.0.1:9077"
  }
}
```

The proxy routes by incoming `Host`, rewrites `Host` to the selected upstream,
and rewrites a same-origin `Origin` to the target scheme/host, so the dashboard
sees `Host: 127.0.0.1:9077` and a same-origin `Origin`; unmatched hosts still
fall back to `--opencode-url`. The `<dashboard-host>` DNS record must point at
the proxy's public address, and the hostname must be included as a DNS SAN in
the proxy's TLS server certificate (the certificate issued for the proxy
listener). If the SAN or DNS record is missing, browsers reject the TLS
certificate for that hostname even though the route works locally. The
dashboard SPA uses root-absolute `/assets/...` and `/api/invoke` paths, so
serve it at the root path, not a subpath. No change to the opencode-proxy
source tree is required for these deployment docs; configure its `routes`
table and certificate SAN on the host as part of deployment.

## NativeLink host service

`deploy/nativelink/config.json5` configures the pinned NativeLink binary
staged at `/usr/local/bin/nativelink`. The local worker sets
`entrypoint` to `/usr/local/bin/nativelink-worker-entrypoint`; that static C
wrapper calls `setpriority` with nice `+10` and execs the action command so
every worker action and its descendants inherit the lower priority while the
NativeLink server itself keeps its default nice value.
`systemd/harness-nativelink.service` runs it as a host service with
`ExecStart=/usr/local/bin/nativelink /etc/nativelink/config.json5`,
`StateDirectory=nativelink`, `RequiresMountsFor=/var/lib/nativelink`,
`Restart=always`, and `OOMPolicy=continue`; it depends on no container
runtime. The cache and work paths under `/var/lib/nativelink` are intended to
live on a separate disk mounted there.

The service listens only on loopback: `127.0.0.1:50051` serves CAS, AC,
execution, capabilities, and bytestream for the default and `main` instance
names, while `127.0.0.1:50061` serves the worker API, admin, and health
endpoints. Stores and work directories live under `/var/lib/nativelink`
(CAS fast filesystem store capped at 48 GiB (48 * 2^30 bytes), AC filesystem store
capped at 8 GiB (2^33 bytes), slow CAS store no-op, work directory
`/var/lib/nativelink/work`). `systemd/harness-opencode.service` starts after
and wants `harness-nativelink.service` and supplies the matching
`NATIVELINK_HOST`/`NATIVELINK_PORT`/`NATIVELINK_SCHEME` values; the
entrypoint writes those as `--remote_cache` and `--remote_executor` in
`/root/.bazelrc.remote`.

`deploy` installs the config into `--nativelink-dir` (default
`/etc/nativelink`) and the binary into `--bin-dir` (default
`/usr/local/bin`), preserving the archive modes. The staged systemd unit is
included in the same operator guidance block as the other units.

## Retiring an existing Playwright host install

The Playwright OCI image, `playwright-container.tar`, and
`systemd/harness-playwright.service` are no longer built, archived, or staged,
and `deploy` no longer performs a Playwright smoke check. Existing host state
is left untouched. On a host previously deployed with them, remove them
manually if no longer needed:

```sh
sudo systemctl disable --now harness-playwright.service
sudo rm -f /etc/systemd/system/harness-playwright.service
sudo systemctl daemon-reload
sudo ctr images rm harness/playwright:latest
```

The shared Playwright Node client package remains in the staged skills tree
for `dnn-latest` and `engineering-blog-trends`; those skills require an
externally supplied `PLAYWRIGHT_WS_ENDPOINT` or a local Chromium install.
