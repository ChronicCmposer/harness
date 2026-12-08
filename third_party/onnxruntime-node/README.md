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
supplies them. Bun 1.4.4 -- the runtime embedded in OpenCode 2.4.5 -- loads it
in-process.

## Host tooling

The extension prunes the multi-platform npm tarballs with the host `tar`
tool (`tar xzf ... --strip-components=1 --wildcards`). Starlark's
`ctx.extract` has no include-list, so pruning every non-arm64 slice in
Starlark is not practical. Fetching requires GNU-compatible `tar` on `PATH`;
the extension fails with an explicit message if it is missing. Downloads
remain SHA-256-verified.

Licensing: MIT (Microsoft). See `NOTICE`.
