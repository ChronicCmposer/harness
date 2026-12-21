# onnxruntime-node (linux/arm64 slice)

Pinned npm packages:

| Package | Version | SHA-256 |
| --- | --- | --- |
| `onnxruntime-node` | `1.30.0` | `6e3390d6...291e75` |
| `onnxruntime-common` | `1.30.0` | `7906c439...707d5f` |

The extension downloads both tarballs, verifies their SHA-256, and keeps only
the files the linux/arm64 runtime needs: `package.json`, `dist/`, `lib/`, and
`bin/napi-v6/linux/arm64/{onnxruntime_binding.node,libonnxruntime.so.1}`. The
result is ~25 MiB instead of ~288 MiB.

`onnxruntime_binding.node` is a Node-API v6 addon. It is glibc-linked and needs
`libstdc++.so.6` (`GLIBCXX_3.4.21`) and `libgcc_s.so.1`; `//third_party/glibc-userland`
supplies them. Bun 1.4.4 -- the pinned runtime embedded in the source-built
OpenCode v2.6.6 -- loads it in-process.

## Host tooling

The extension only downloads and SHA-256-verifies the tarballs. Pruning and
extracting the linux/arm64 slice happens at build time through the Go tool
`//tools/tar_slice:tar_extract` (`tar_extract` Starlark rule in
`tools/tar_slice/extract.bzl`), which reads the gzip stream directly and writes
a Bazel tree artifact. No host `tar` executable is required.

Licensing: MIT (Microsoft). See `NOTICE`.
