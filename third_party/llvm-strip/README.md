# llvm-strip wrapper

This package aliases the prebuilt LLVM minimal `llvm-strip` binary exposed by the
existing `llvm` Bazel dependency.

- Upstream source: the `llvm` 0.8.27 module's `llvm_toolchain_minimal` prebuilt
  repository for linux/aarch64.
- The wrapper is linux/aarch64-oriented and is not a standalone pinned archive.
- Consumer label: `//third_party/llvm-strip:strip`.
