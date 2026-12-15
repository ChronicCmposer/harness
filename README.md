# harness

A minimal Bazel 9 C++ project using bzlmod.

## Layout

| Path | Purpose |
| --- | --- |
| `core/` | Core library, image/rootfs build, and tests |
| `deploy/` | Deployment staging binary, README, and release packaging |
| `plugins/` | Plugin sources, per-plugin archives, and `plugins_index` |
| `rules/` | Repo-local Bazel rules (`deploy_binary`, `plugin_index`, `publish`, `build_info`) |
| `third_party/` | Vendored source code and third-party integration points |
| `tools/` | Developer scripts, plugin index, build info, and verification tooling |

## Prerequisites

- Bazel 9.3.3 (pinned in `.bazelversion`; Bazelisk is recommended)
- A C++ toolchain available on `PATH` (`gcc` or `clang`)
- The Rust toolchain is Bazel-managed via `rules_rs`; no host `cargo` or
  `rustc` is required.
- Host archive tools used by repository rules: GNU-compatible `tar` for
  `third_party/onnxruntime-node`, and `dpkg-deb` (or `ar` + `tar` + `sh`) for
  `third_party/glibc-userland`. All downloads are SHA-256-verified; see each
  package's README.

## Commands

```sh
bazel build //...
bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/...
bazel run //tools:verify
```

The release deployment tar is built at
`//:harness_opencode_arm64_deployment`; see `deploy/README.md` for its layout,
deploy binary contract, and host paths.

`//core:opencode_image_test` and `//core:opencode_mount_test` need `bwrap` and
unprivileged user namespaces on a linux/aarch64 host; CI validating host state
should pass `--nocache_test_results`.

The project is bzlmod-only; there is no `WORKSPACE` file. Add external
dependencies to `MODULE.bazel` and load rule symbols explicitly in each
`BUILD.bazel`.
