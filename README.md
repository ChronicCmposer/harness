# harness

A minimal Bazel 9 C++ project using bzlmod.

## Layout

| Path | Purpose |
| --- | --- |
| `agents/` | OpenCode agent definitions (`minimal.md`, `maximal.md`) |
| `tools/dot-opencode/` | Committed source for project-local OpenCode config, plugins, and skills (staged into git-ignored `.opencode/`, not packaged into images) |
| `core/` | Core library, OpenCode and dashboard image/rootfs builds, wrappers, and tests |
| `deploy/` | Deployment staging binary, README, credentials/systemd staging, and release packaging |
| `plugins/` | Plugin sources, per-plugin archives, and `plugins_index` |
| `rules/` | Repo-local Bazel rules (`deploy_binary`, `plugin_index`, `publish`, `build_info`) |
| `skills/` | Selected OpenCode skills and their runtime packaging |
| `systemd/` | `harness-dashboard.service`, `harness-nativelink.service`, and `harness-opencode.service` units |
| `third_party/` | Vendored source code and third-party integration points (including pinned `brave-search-mcp`, `playwright`, and `yt-dlp`) |
| `tools/` | Developer scripts, plugin index, build info, and verification tooling |
| `docs/` | Migration inventory (`opencode-config-migration.md`) and defect logs |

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

The release deployment tars are built at
`//:harness_opencode_arm64_deployment` and
`//:harness_deepseek_arm64_deployment`; see `deploy/README.md` for each
archive's layout, deploy binary contract, systemd/credential staging, preflight
checks, and host paths. The static C ABI archive is built at
`//:libharness_linux_aarch64_musl` (`libharness-linux-aarch64-musl.tar.gz`) and
published as `libharness-linux-aarch64-musl-vX.Y.Z.tar.gz`; see
`core/framework/libharness/README.md` for its layout, C ABI, and static link
flags. See `docs/opencode-config-migration.md` for the global config inventory,
migration/omission decisions, runtime/secrets contract, and known limitations.

Targeted runtime checks:

```sh
bazel test //deploy:deploy_test --nocache_test_results
bazel test //core:opencode_mount_test //core:opencode_image_test //core:dashboard_image_test --nocache_test_results
bazel test //third_party/brave-search-mcp:runtime_test //third_party:third_party_verification --nocache_test_results
```

## Workspace tools and releases

The project-local OpenCode release plugin lives at
`tools/dot-opencode/plugins/harness-release/` (not in `plugins/opencode/`, the
image plugin archives, the deployment index, or `/config/opencode/plugins`). It
exposes `harness_commit`, `harness_bump_patch`, `harness_release_build`, and
`harness_release_publish`; see
`tools/dot-opencode/plugins/harness-release/README.md`. The matching workflow
skill lives at `tools/dot-opencode/skills/harness-release-workflow/` and
documents the required tool sequence, prerequisites, and failure handling for
future agents. The committed OpenCode config, plugin, and skill sources are
staged into the git-ignored `.opencode/` tree as relative symlinks with:

```sh
bazel run //tools/dot-opencode:stage
```

Verify the staging tool and plugin with:

```sh
bazel test //tools/dot-opencode/...
```

`third_party/workspace-tools/` pins the shared `workspace-tools` `v0.1.3`
release archives (`pin_amd64.json`, `pin_arm64.json`, SHA-256 verified) and
materializes the matching host-architecture `workspace_status`, `publish`, and
`bump_version` binaries at `bazel-bin/third_party/workspace-tools/`.

Bootstrap the workspace status tool once after checkout (it is a generated
Bazel output, not checked in):

```sh
bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status
```

Bump the latest release tag through the thin Harness wrapper, which resolves
the pinned binary from Bazel runfiles and supplies `--branch main
--message-prefix harness` before forwarding caller flags:

```sh
bazel run //:bump_version -- patch
bazel run //:bump_version -- minor
bazel run //:bump_version -- major
```

`bump_version` uses the in-process workspace-tools Git bridge (no `git`
subprocess and no `BUMP_VERSION_GIT` override). Its strict preflight requires
a clean tree, branch `main` at HEAD, every configured remote's `main` at local
HEAD, and the highest `vMAJOR.MINOR.PATCH` tag reachable from HEAD; it creates
an annotated `<message-prefix> vX.Y.Z` tag and pushes it without force to every
configured remote.

Default builds emit placeholder provenance (`GIT_TAG=v0.0.0` and a 40-zero
commit) in `BUILD-INFO.txt`. Strict release stamping requires a clean tree on
branch `main`, an annotated `vX.Y.Z` tag at HEAD, and matching `main` and tag
refs on every configured remote:

```sh
bazel build --config=release //:harness_opencode_arm64_deployment //:libharness_linux_aarch64_musl
```

The canonical release publish invocation is:

```sh
bazel run --config=release //:publish
```

`//:publish` runs the pinned strict `publish` tool over the OpenCode
deployment archive and the libharness archive. It verifies provenance and target
freshness before copying versioned archives to `~/Downloads` and printing
SHA-256 checksums. Plain
`bazel run //:publish` uses the default build configuration, which is
unstamped (`GIT_TAG=v0.0.0` and a 40-zero commit); it can publish an unstamped
artifact and must not be used as the release invocation. Publish preflight
expects an annotated `vX.Y.Z` tag on `main` at HEAD with `main` and the tag
pushed to all configured remotes; do not fake a tag or bypass the preflight.

The current `libharness` release is `v0.3.32` (shared build_info tool):

- Tag commit: `406137bbe2a8944de47aa29e9aacb688d24f0a10`
- Release: `https://github.com/ChronicCmposer/harness/releases/tag/v0.3.32`
- Asset URL:
  `https://github.com/ChronicCmposer/harness/releases/download/v0.3.32/libharness-linux-aarch64-musl-v0.3.32.tar.gz`
  (17,015,699 bytes)
- Archive SHA-256:
  `d3dbc5591e9072780050609079dc4d99a0863dd6fbf54819794a0a1e46432aaf`
- `lib/libharness.a` SHA-256:
  `3350c0bb640db45c9b4a06a6a57c811406715c9ed62775d2d1c8ab5188c8bbe3`
- `include/libharness.h` SHA-256:
  `c9a64ec829382fb8da9b2ac50a622fcd50876b1bb899ec27b7f0a18ff6b8de36`
- Published: 2026-12-27T20:13:05Z

`//core:opencode_image_test` and `//core:opencode_mount_test` run under the
Bazel-provided `//tools/bwrap`
wrapper backed by the test-only pinned Debian bubblewrap in
`third_party/bubblewrap`; they need unprivileged user namespaces on a
linux/aarch64 host and do not use a host `bwrap` on `PATH`. The mount test also
stages the real config/plugins/units through `deploy` with shimmed
`ctr`/`systemd-creds`. CI validating host state should pass
`--nocache_test_results`.

The project is bzlmod-only; there is no `WORKSPACE` file. Add external
dependencies to `MODULE.bazel` and load rule symbols explicitly in each
`BUILD.bazel`.
