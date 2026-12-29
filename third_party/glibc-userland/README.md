# glibc-userland

Minimal glibc runtime for the `opencode_image` and `harness_image`. The pinned
OpenCode release asset and the DeepSeek harness wheel binary are dynamically
linked against glibc, so the scratch images need a loader and C/C++ runtime
before `/bin/opencode` or `/bin/harness` can `execve`.

Pinned Debian bookworm arm64 packages (`pin.json` is the source of truth; libc6 is from the Debian security pool):

| Package | Version | Supplies |
| --- | --- | --- |
| `libc6` | `2.36-9+deb12u15` | `ld-linux-aarch64.so.1`, `libc.so.6`, `libm.so.6`, `libpthread.so.0`, `libdl.so.2`, `libutil.so.1` |
| `libstdc++6` | `12.2.0-14+deb12u1` | `libstdc++.so.6` (`GLIBCXX_3.4.21+`) |
| `libgcc-s1` | `12.2.0-14+deb12u1` | `libgcc_s.so.1` |

This exceeds the minimum requested by `onnxruntime-node@1.31.1` (glibc >= 2.28,
`GLIBCXX_3.4.21`, `libgcc_s`) and by the OpenCode binary (glibc >= 2.17).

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
