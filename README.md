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

## Commands

```sh
bazel build //:harness
bazel test //core:hello_test
bazel run //:harness
./tools/verify.sh
```

The project is bzlmod-only; there is no `WORKSPACE` file. Add external
dependencies to `MODULE.bazel` and load rule symbols explicitly in each
`BUILD.bazel`.
