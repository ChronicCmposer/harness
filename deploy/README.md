# deploy

Deployment manifests, packaging assets, and release configuration belong here.
No deployable target is defined yet; add package-specific targets as the
project takes shape.

## opencode image runtime contract

`//core:opencode_image` is a scratch OCI image (linux/arm64) with no `USER`
directive, so it runs as **root (uid 0, gid 0)**. This is deliberate for now:

- `/bin/opencode` and its glibc userland under `/lib` and `/usr/lib` are
  root-owned and mode `0555`/`0644`; they are only read at runtime.
- The plugin tree at `/root/.config/opencode/plugins/opencode-magic-context`
  is root-owned. `HOME=/root` makes OpenCode and the plugin discover it.
- The entrypoint seeds `/data` before `execve`:
  `/data/models/.pooling-metadata/<sha256>/resolution.json` plus
  `/data/models/Xenova/all-MiniLM-L6-v2 -> <plugin>/models/...`.

`/data` is the only writable path the runtime needs; mount a writable volume
there and make it owned by uid 0 (e.g. `--mount type=volume,...` with default
ownership, or `chown 0:0` on a host bind mount). With a read-only `/data`,
OpenCode still starts but the plugin falls back to its default model-cache
behavior and the offline pooling preflight may contact Hugging Face.

Running as a non-root user would require chowning the rootfs and plugin tree
and giving that UID write access to `/data`; that change is not made here to
avoid weakening the rootfs modes or needing `--chown` in every tar layer.
