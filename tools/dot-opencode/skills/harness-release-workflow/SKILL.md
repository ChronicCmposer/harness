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
- Done: commit + `vX.Y.Z` tag pushed to all remotes, build OK, publish reports both deployment archives (`/root/Downloads/harness-opencode-arm64-deployment-vX.Y.Z.tar.gz` and `/root/Downloads/harness-deepseek-arm64-deployment-vX.Y.Z.tar.gz`).
- Missing tools: `bazel run //tools/dot-opencode:stage`, reload OpenCode.
