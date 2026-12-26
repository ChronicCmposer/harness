# Agent notes

## Build policy

The project is Bazel-only (bzlmod). The canonical verification commands are:

```build-policy
[verify]
build = "bazel build //..."
test = "bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/..."
verify = "bazel run //tools:verify"
```

Do not add a `WORKSPACE` file. Load every rule symbol explicitly from its module.

Do not add a new link-producing target (`rust_test`, `rust_binary`, `cc_test`,
`cc_binary`, `go_test`, `go_binary`) that transitively depends on
`//third_party/cpython:libpython`: it statically links the large libpython 3.15
archive and adds a slow link action. The allowed link targets are enumerated in
`tools/lint/libpython_link/main.go` and checked by `bazel run
//tools/lint/libpython_link:check` (part of `//tools:verify`). Prefer folding new
tests into an existing test binary (for example `core/tools/python_eval:python_eval_suite_test`)
or update the allowlist with an explicit justification.

`//core:opencode_image_test`, `//core:opencode_mount_test`, and
`//core:playwright_image_test` compose the real image layers and run them under
the Bazel-provided `//tools/bwrap` wrapper, backed by the test-only pinned
Debian bubblewrap in `third_party/bubblewrap`; they need unprivileged user
namespaces on a linux/aarch64 host and do not use a host `bwrap` on `PATH`.
The mount test stages the real config, plugins, and systemd units through
`deploy` with shimmed `ctr`/`systemd-creds`. When validating host state, run CI
with `--nocache_test_results` so a cached pass cannot mask a broken host.

Migration inventory/decisions and the runtime/secrets contract are in
`docs/opencode-config-migration.md`.

## Provenance, releases, and publish

- The project-local OpenCode release plugin lives only at
  `tools/dot-opencode/plugins/harness-release/`; it is not part of the image
  plugins, deployment plugin index, or `/config/opencode/plugins`. The matching
  workflow skill lives only at
  `tools/dot-opencode/skills/harness-release-workflow/`. Committed project
  OpenCode sources under `tools/dot-opencode/` stage into the git-ignored
  `.opencode/` tree via `bazel run //tools/dot-opencode:stage`. Verify with
  `bazel test //tools/dot-opencode/...`.
- `workspace_status`, `publish`, and the shared `bump_version` implementation
  come from the pinned shared `workspace-tools` `v0.1.3` archives under
  `third_party/workspace-tools/`; bootstrap with
  `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status`
  after checkout. `//:bump_version` is a thin Go wrapper that resolves the
  pinned binary from runfiles and supplies `--branch main --message-prefix
  harness`; workspace-tools uses its in-process Git bridge, with no
  `BUMP_VERSION_GIT` or external `git` subprocess.
- Default builds are unstamped (`GIT_TAG=v0.0.0`, 40-zero commit). Stamped
  builds use `--config=release` (strict preflight: clean tree, branch `main`,
  annotated `vX.Y.Z` tag at HEAD, and all remotes synced at the tag and `main`).
- The canonical release publish invocation is
  `bazel run --config=release //:publish`. `//:publish` wraps the pinned strict
  `publish` binary and publishes both the OpenCode and DeepSeek harness
  deployment archives. Plain `bazel run //:publish` uses the unstamped default
  build configuration and can publish an unstamped artifact; it must not be
  used as the release invocation. Publish preflight expects an annotated
  `vX.Y.Z` tag on `main` at HEAD with `main` and the tag pushed to all
  configured remotes; never fake a tag or bypass the checks.
