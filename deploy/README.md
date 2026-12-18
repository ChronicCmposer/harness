# deploy

Deployment manifests, packaging assets, and the `deploy` binary live here.
There are two parallel deployment archives: the OpenCode deployment archive
(`//:harness_opencode_arm64_deployment`) and the DeepSeek harness deployment
archive (`//:harness_deepseek_arm64_deployment`). `deploy` stages per-plugin
archives and deployment config from an extracted OpenCode deployment archive
onto host directories; that archive carries everything needed to do that.

## Release tar layouts

### OpenCode deployment archive

`//:harness_opencode_arm64_deployment` (`harness-opencode-arm64-deployment.tar.gz`)
contains:

| Entry | Mode | Purpose |
| --- | --- | --- |
| `deploy` | `0755` | Staging executable |
| `plugins/index.json` | `0644` | Plugin index (name, archive, sha256, relative paths) |
| `plugins/current-time.tar.gz` | `0644` | Plugin archive |
| `plugins/direnv.tar.gz` | `0644` | Plugin archive |
| `plugins/no-bash-contract.tar.gz` | `0644` | Plugin archive |
| `plugins/count-deepseek-tokens.tar.gz` | `0644` | Plugin archive |
| `plugins/magic-context.tar.gz` | `0644` | Plugin archive (includes model and onnxruntime-node) |
| `config/direnv/direnv.toml` | `0644` | Direnv config (source `core/direnv.toml`) |
| `config/cortexkit/magic-context.jsonc` | `0644` | Magic Context config |
| `opencode-container.tar` | `0644` | The OpenCode OCI image tarball |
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

Additional flags:

- `--log-level <LEVEL>` — `trace`, `debug`, `info`, `warn`, `error` (default
  `info`; fallback `DEPLOY_LOG_LEVEL`; the CLI wins over the env var).
- `--merge-tool <TEMPLATE>` — merge command template using `{old}`,
  `{merged}`, and `{new}` (fallback `DEPLOY_MERGE_TOOL`).
- `--help` / `-h` — print usage.

## Deploy behaviour

1. Creates the plugin and config directories if needed and logs their
   canonical paths.
2. Reads `plugins/index.json` from the deployment root and verifies it:
   rejects malformed JSON, duplicate plugin names, unsafe names or relative
   paths, missing archives, archives escaping the plugin directory, sha256
   mismatches, and `.tar.gz` archives present in `plugins/` but absent from the
   index.
3. Extracts each plugin archive into a temporary staging tree, rejecting
   absolute/parent-traversal entries, unsafe symlink targets/targets escaping
   the archive root, and unsupported tar entry types. The extracted file list
   must exactly match the index's `paths` list.
4. Stages plugin files under `<plugin-dir>/<name>/` and the deployment
   `config/` subtree under `<config-dir>/` (missing `config/` is skipped).
5. Resolves any text conflicts interactively (see below), then applies the
   staged files/symlinks, preserving file modes.
6. Runs registered deploy checks after staging: `containerd` (>= 2.1.9 and
   working `ctr`), and `brave-search` (`BRAVE_API_KEY` must be set and
   non-empty). Any failed check fails the run.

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

## opencode image runtime contract

`//core:opencode_image` is a scratch OCI image (linux/arm64) with no `USER`
directive, so it runs as **root (uid 0, gid 0)**. This is deliberate for now:

- `/bin/opencode` and its glibc userland under `/lib` and `/usr/lib` are
  root-owned and mode `0555`/`0644`; they are only read at runtime.
- Plugins are not baked into the image. `deploy` stages them on the host under
  `/var/lib/opencode/plugins/<plugin-name>` (names: `current-time`, `direnv`,
  `no-bash-contract`, `count-deepseek-tokens`, `magic-context`), and the host
  plugin directory is mounted into the container at
  `/config/opencode/plugins/`. `XDG_CONFIG_HOME=/config` makes OpenCode discover
  them.
- Deployment config is staged on the host under `/var/lib/opencode/config` and
  mounted at `/config`: `direnv/direnv.toml` lands at
  `/config/direnv/direnv.toml` and `cortexkit/magic-context.jsonc` lands at
  `/config/cortexkit/magic-context.jsonc`.
- The entrypoint seeds `/data` before `execve`:
  `/data/models/.pooling-metadata/<sha256>/resolution.json` plus
  `/data/models/Xenova/all-MiniLM-L6-v2 ->
  /config/opencode/plugins/magic-context/models/...`.

The image declares four XDG storage roots, each created mode `0755` at build
time:

| Env | Root | OpenCode resolves |
| --- | --- | --- |
| `XDG_DATA_HOME` | `/data` | `/data/opencode` (plugin state still uses `/data` directly via `MAGIC_CONTEXT_STORAGE_DIR`) |
| `XDG_STATE_HOME` | `/state` | `/state/opencode` |
| `XDG_CACHE_HOME` | `/cache` | `/cache/opencode` |
| `XDG_CONFIG_HOME` | `/config` | `/config/opencode` (discovered `opencode` config subtree and mounted plugins; Magic Context config is injected from `/config/cortexkit/magic-context.jsonc`) |

Because OpenCode now writes under all four roots, `/data`, `/state`, `/cache`,
and `/config` are the writable paths the runtime persists. Mount writable
volumes for whichever of them must survive container replacement (at minimum
`/data` for storage and `/state` for session state) and make them owned by uid 0
(e.g. `--mount type=volume,...` with default ownership, or `chown 0:0` on a host
bind mount). Mount the staged host plugin directory at
`/config/opencode/plugins` and the staged host config directory at `/config`;
`/config` is read-only at runtime except for plugin state.

With a read-only `/data`, OpenCode still starts but the plugin falls back to its
default model-cache behavior and the offline pooling preflight may contact
Hugging Face. A read-only `/state`, `/cache`, or `/config` degrades the
corresponding OpenCode feature rather than preventing startup.

Running as a non-root user would require chowning the rootfs and staged plugin
tree and giving that UID write access to `/data`, `/state`, `/cache`, and `/config`;
that change is not made here to avoid weakening the rootfs modes or needing
`--chown` in every tar layer.
