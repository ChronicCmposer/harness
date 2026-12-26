# tools

Developer tooling and repository scripts.

- `bazel run //tools:verify` runs the canonical gate from the workspace root:
  the libpython link guard, `bazel build //...`, then
  `bazel test //third_party/... //core/... //tools/...`. It stops at the first
  failing command and exits non-zero.
- `bazel run //:bump_version -- [major|minor|patch]` bumps the latest release
  tag via the thin Go wrapper in `tools/bump_version`, which resolves the
  pinned workspace-tools binary and supplies `--branch main --message-prefix
  harness`.
- `//tools/bwrap` is a thin Go launcher for the test-only pinned Debian
  bubblewrap in `third_party/bubblewrap`; it resolves the binary and shared
  libraries from Bazel runfiles, prepends their directories to
  `LD_LIBRARY_PATH`, and forwards all arguments unchanged. The image/runtime
  tests depend on it instead of a host `bwrap`.
- `bazel run //tools/lint/libpython_link:check` fails if a new link-producing
  target transitively depends on `//third_party/cpython:libpython` without being
  on the explicit allowlist; see `tools/lint/libpython_link/main.go`.
- `bazel run //tools/bash_patch:bash_patch -- <context-diff> <unified-diff>`
  converts GNU Bash context-diff patch files into unified diffs accepted by
  Bazel `ctx.patch`; the committed files under `third_party/bash/patches/`
  are generated with it.
- `//tools/tar_slice:tar_extract` is a Go gzip/tar extractor used at build
  time through the `tar_extract` Starlark rule (`extract.bzl`) to produce the
  pruned linux/arm64 `onnxruntime-node` tree artifact without a host `tar`.
