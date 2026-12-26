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

For provenance, builds, and publish, use the `harness-release-workflow` skill.
