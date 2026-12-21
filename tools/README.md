# tools

Developer tooling and repository scripts.

- `bazel run //tools:verify` runs the canonical gate from the workspace root:
  `bazel build //...` followed by
  `bazel test //third_party/... //core/... //tools/...`. It stops at the first
  failing command and exits non-zero.
- `bazel run //tools/bash_patch:bash_patch -- <context-diff> <unified-diff>`
  converts GNU Bash context-diff patch files into unified diffs accepted by
  Bazel `ctx.patch`; the committed files under `third_party/bash/patches/`
  are generated with it.
- `//tools/tar_slice:tar_extract` is a Go gzip/tar extractor used at build
  time through the `tar_extract` Starlark rule (`extract.bzl`) to produce the
  pruned linux/arm64 `onnxruntime-node` tree artifact without a host `tar`.
