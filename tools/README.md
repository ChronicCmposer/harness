# tools

Developer tooling and repository scripts.

- `bazel run //tools:verify` runs the canonical gate from the workspace root:
  `bazel build //...` followed by
  `bazel test //third_party/... //core/... //tools/...`. It stops at the first
  failing command and exits non-zero.
