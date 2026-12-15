# Phase 1 Report — Rust Deploy Executable + Bazel Rules

## Files changed / created

Created:
- `deploy/main.rs`
- `deploy/cli.rs`
- `deploy/containerd_check.rs`
- `deploy/tests.rs`
- `rules/deploy.bzl`
- `tools/plugin_index/main.go`
- `tools/plugin_index/main_test.go`
- `tools/plugin_index/BUILD.bazel`
- `plugins/opencode/brave-search/deploy_check.rs`
- `.parallel-implement/deploy-phase1/PHASE1_REPORT.md`
- `.parallel-implement/deploy-phase1/DEFECTS.md`

Modified:
- `deploy/BUILD.bazel` — added `deploy_api`, `deploy`, `deploy_test`; removed temporary `hello` target.
- `deploy/api.rs` — added check anchor emitted by `register_check!`.
- `deploy/index.rs` — added `parse_index_str`, surrogate-pair support, schema/path validation, tests; fixed unused-variable warning.
- `deploy/merge.rs` — required `{old}`, `{merged}`, `{new}` placeholders, rejected unknown/malformed placeholders, preserved empty quoted args, added tests.
- `deploy/logging.rs` — sanitized all control characters, added logging tests.
- `deploy/archive.rs` — normalized safe archive paths, validated symlink targets, added tests.
- `deploy/sha256.rs` — added known-vector and incremental tests.
- `deploy/staging.rs` — unique temp dirs, masked modes, updated imports, added staging/apply tests.
- `rules/BUILD.bazel` — exported `deploy.bzl`.
- `plugins/opencode/brave-search/BUILD.bazel` — added `brave_search_deploy_check` rust_library.

Removed:
- `deploy/hello.rs`

## Implementation summary

- `deploy` implements the settled CLI: deployment root (binary directory with cwd fallback), plugin/config dirs, log level with `DEPLOY_LOG_LEVEL` fallback, merge template with `DEPLOY_MERGE_TOOL` fallback.
- `deploy_api` contains the check API plus logging and depends only on `//third_party/log:log`.
- Core `containerd` check verifies `containerd --version` semver >= 2.1.9 and `ctr --version`.
- `register_check!` registers checks in `harness_deploy_checks`; `registered_checks()` enumerates sorted checks.
- `deploy_binary` generates a crate root that includes `main.rs`, declares sibling module sources, emits `use <crate> as _;`, and adds an `#[used]` anchor referencing each check crate's `__harness_deploy_check_anchor` so the linker extracts the registered static.
- `plugin_index` Starlark rule invokes the stdlib-only Go `tools/plugin_index` binary, producing sorted plugin entries with `name`, `archive`, `sha256`, and sorted non-directory `paths`.
- Existing packaging/image tar, plugin layout, and old C entrypoint check were left unchanged.

## Verification

1. Build (exit 0):
   ```
   bazel build --workspace_status_command=/bin/true \
     //deploy/... //rules/... //tools/plugin_index/... \
     //plugins/opencode/brave-search:brave_search_deploy_check
   ```
   Result: `Build completed successfully`; no Rust warnings after cleanup.

2. Tests (exit 0):
   ```
   bazel test --workspace_status_command=/bin/true \
     //deploy/... //tools/plugin_index/... --test_output=errors
   ```
   Result:
   - `//deploy:deploy_test` PASSED
   - `//tools/plugin_index:plugin_index_test` PASSED

3. Runtime check registration:
   ```
   PATH=/nonexistent bazel-bin/deploy/deploy --deployment-root /d --plugin-dir /p --config-dir /c
   ```
   Result reports both checks:
   ```
   check brave-search: BRAVE_API_KEY is not set
   check containerd: containerd is not available: ...
   deploy: 2 deploy check(s) failed
   ```

4. End-to-end `plugin_index` rule check (temporary package, removed afterward):
   - Built an index from two temporary tar.gz archives (`zeta`, `alpha`).
   - Confirmed entries sorted by plugin name, top-level `plugins`, archive basename, 64-char sha256, and sorted non-directory paths.

5. Whitespace check on Phase 1 files passed (`git diff --check` reports only pre-existing whitespace in `plugins/opencode/magic-context/BUILD.bazel`, outside this phase).

## Review findings

See `DEFECTS.md`; no blocking defects found. Remaining items are low/info limitations accepted or deferred for Phase 1.
