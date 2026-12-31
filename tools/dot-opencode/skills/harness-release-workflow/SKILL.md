---
name: harness-release-workflow
description: Use when running the harness release workflow or its harness_* release tools.
---

# harness release workflow

Run in order; end with publish unless told otherwise.

1. `harness_commit({ message })`
2. `harness_bump_patch()`
3. `harness_release_build()`
4. `harness_release_publish()`

- On failure, stop and report the error/log tail.
- Done: commit + `vX.Y.Z` tag pushed to all remotes, build OK, publish reports the OpenCode deployment archive (`/root/Downloads/harness-opencode-arm64-deployment-vX.Y.Z.tar.gz`), the libharness archive (`/root/Downloads/libharness-linux-aarch64-musl-vX.Y.Z.tar.gz`), the libmcp archive (`/root/Downloads/libmcp-linux-aarch64-musl-vX.Y.Z.tar.gz`), and the libmcp-opencode archive (`/root/Downloads/libmcp-opencode-vX.Y.Z.tar.gz`).
- Uploading `libharness-linux-aarch64-musl-vX.Y.Z.tar.gz` to the matching GitHub release is a separate step that requires explicit user approval.
- Missing tools: `bazel run //tools/dot-opencode:stage`, reload OpenCode.

## Release requirements

- Default builds are unstamped (`GIT_TAG=v0.0.0`, 40-zero commit). Stamped
  builds use `--config=release`, whose strict preflight requires a clean tree,
  branch `main`, an annotated `vX.Y.Z` tag at HEAD, and all remotes synced at
  the tag and `main`.
- The canonical publish invocation is `bazel run --config=release //:publish`
  (run by `harness_release_publish`, which builds first). Plain
  `bazel run //:publish` publishes an unstamped artifact and must not be used.
- Never fake a tag or bypass the preflight checks.
- `workspace_status`, `publish`, and `bump_version` come from the pinned
  `workspace-tools` v0.1.3 archives under `third_party/workspace-tools/`;
  `harness_release_build` bootstraps `workspace_status` when missing.
