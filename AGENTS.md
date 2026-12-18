# Agent notes

## Build policy

The project is Bazel-only (bzlmod). The canonical verification commands are:

```build-policy
[verify]
build = "bazel build //..."
test = "bazel test //third_party/... //core/... //tools/..."
verify = "bazel run //tools:verify"
```

Do not add a `WORKSPACE` file. Load every rule symbol explicitly from its module.

`//core:opencode_image_test` and `//core:opencode_mount_test` compose the real
image layers (the mount test also stages and mounts plugins/config) and run
them under `bwrap`, so they need `bwrap` plus unprivileged user namespaces on a
linux/aarch64 host. When validating host state, run CI with `--nocache_test_results` so a
cached pass cannot mask a broken host.

## Provenance, releases, and publish

- `workspace_status` and `publish` come from the pinned shared
  `workspace-tools` `v0.1.1` archives under `third_party/workspace-tools/`;
  bootstrap with
  `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status`
  after checkout.
- Default builds are unstamped (`GIT_TAG=v0.0.0`, 40-zero commit). Stamped
  builds use `--config=release` (strict preflight: clean tree, branch `main`,
  annotated `vX.Y.Z` tag at HEAD, and all remotes synced at the tag and `main`).
- `//:publish` wraps the pinned strict `publish` binary and publishes both the
  OpenCode and DeepSeek harness deployment archives. The planned release state
  for the commit containing this work is an annotated `v0.2.0` tag on `main`,
  with `main` and the tag pushed to all configured remotes. Publish preflight
  expects that tag state; never fake a tag or bypass the checks.
