# harness

A minimal Bazel 9 C++ project using bzlmod.

## Layout

| Path | Purpose |
| --- | --- |
| `core/` | Core library, executable, and tests |
| `third_party/` | Vendored source code and third-party integration points |
| `deploy/` | Deployment manifests and packaging assets |
| `tools/` | Developer scripts and repository tooling |

## Prerequisites

- Bazel 9.3.3 (pinned in `.bazelversion`; Bazelisk is recommended)
- A C++ toolchain available on `PATH` (`gcc` or `clang`)
- Host archive tools used by repository rules: GNU-compatible `tar` for
  `third_party/onnxruntime-node`, and `dpkg-deb` (or `ar` + `tar` + `sh`) for
  `third_party/glibc-userland`. All downloads are SHA-256-verified; see each
  package's README.

## Commands

```sh
bazel build //...
bazel test //third_party/... //core/... //tools/...
bazel run //tools:verify
```

`//core:opencode_image_test` needs `bwrap` and unprivileged user namespaces on a
linux/aarch64 host; CI validating host state should pass `--nocache_test_results`.

The project is bzlmod-only; there is no `WORKSPACE` file. Add external
dependencies to `MODULE.bazel` and load rule symbols explicitly in each
`BUILD.bazel`.
