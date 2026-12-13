# deploy

Deployment manifests, packaging assets, and release configuration belong here.
No deployable target is defined yet; add package-specific targets as the
project takes shape.

## opencode image runtime contract

`//core:opencode_image` is a scratch OCI image (linux/arm64) with no `USER`
directive, so it runs as **root (uid 0, gid 0)**. This is deliberate for now:

- `/bin/opencode` and its glibc userland under `/lib` and `/usr/lib` are
  root-owned and mode `0555`/`0644`; they are only read at runtime.
- The plugin tree at `/config/opencode/plugins/opencode-magic-context` and the
  user config at `/config/cortexkit/magic-context.jsonc` are root-owned.
  `XDG_CONFIG_HOME=/config` makes OpenCode and the plugin discover them.
- The entrypoint seeds `/data` before `execve`:
  `/data/models/.pooling-metadata/<sha256>/resolution.json` plus
  `/data/models/Xenova/all-MiniLM-L6-v2 -> <plugin>/models/...`.

The image declares four XDG storage roots, each created mode `0755` at build
time:

| Env | Root | OpenCode resolves |
| --- | --- | --- |
| `XDG_DATA_HOME` | `/data` | `/data/opencode` (plugin state still uses `/data` directly via `MAGIC_CONTEXT_STORAGE_DIR`) |
| `XDG_STATE_HOME` | `/state` | `/state/opencode` |
| `XDG_CACHE_HOME` | `/cache` | `/cache/opencode` |
| `XDG_CONFIG_HOME` | `/config` | `/config/opencode` (and `/config/cortexkit` for the plugin config) |

Because OpenCode now writes under all four roots, `/data`, `/state`, `/cache`,
and `/config` are the writable paths the runtime persists. Mount writable
volumes for whichever of them must survive container replacement (at minimum
`/data` for storage and `/state` for session state) and make them owned by uid 0
(e.g. `--mount type=volume,...` with default ownership, or `chown 0:0` on a host
bind mount). `/config` is read-only at runtime except for plugin state; keep the
baked plugin/config tree visible by not masking `/config/opencode` and
`/config/cortexkit` unless you supply replacements.

With a read-only `/data`, OpenCode still starts but the plugin falls back to its
default model-cache behavior and the offline pooling preflight may contact
Hugging Face. A read-only `/state`, `/cache`, or `/config` degrades the
corresponding OpenCode feature rather than preventing startup.

Running as a non-root user would require chowning the rootfs and plugin tree
and giving that UID write access to `/data`, `/state`, `/cache`, and `/config`;
that change is not made here to avoid weakening the rootfs modes or needing
`--chown` in every tar layer.
