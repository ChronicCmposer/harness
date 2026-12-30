# glibc-userland

Minimal glibc runtime for the `opencode_image` and `harness_image`. The pinned
OpenCode release asset and the DeepSeek harness wheel binary are dynamically
linked against glibc, so the scratch images need a loader and C/C++ runtime
before `/bin/opencode` or `/bin/harness` can `execve`.

Pinned Debian bookworm arm64 packages (`pin.json` is the source of truth for package versions, URLs, and hashes; libc6 is from the Debian security pool):

| Package | Supplies |
| --- | --- |
| `libc6` | `ld-linux-aarch64.so.1`, `libc.so.6`, `libm.so.6`, `libpthread.so.0`, `libdl.so.2`, `libutil.so.1` |
| `libstdc++6` | `libstdc++.so.6` |
| `libgcc-s1` | `libgcc_s.so.1` |

This exceeds the minimum glibc and C++ runtime requirements of the pinned
`onnxruntime-node` package and the OpenCode binary.

`glibc-userland-module-extension.bzl` downloads each `.deb`, verifies its
SHA-256, and unpacks it with `dpkg-deb -x` (falling back to `ar` + `tar`). The
generated external BUILD exposes the extracted files as concrete targets
(`@glibc_userland//:lib/aarch64-linux-gnu/libc.so.6`, ...); `//core` maps them
into the images with explicit `pkg_tar(files = {...})` maps.

## Host tooling

This rule is not hermetic to the host: Starlark cannot decode the Debian `ar`
container or its xz payload. Fetching therefore requires either `dpkg-deb`, or
`ar`, `tar`, and `sh` (GNU-compatible) on `PATH`. The extension fails with an
explicit message naming the missing tool. Downloads remain SHA-256-verified;
only the local unpack uses host tools.

Licensing: `libc6` is LGPL-2.1+, `libstdc++6` and `libgcc-s1` are GPL-3.0+ with
the GCC runtime-library exception. See `NOTICE`.
