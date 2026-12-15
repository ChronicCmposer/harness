# Phase 3 Report — Deployment Tar Assembly + C Entrypoint Check Removal

## Files changed / created / removed

Created:
- `plugins/BUILD.bazel` — hosts the `//plugins:plugins_index` target (moved out of the root `BUILD.bazel` per follow-up request).
- `.parallel-implement/deploy-phase3/PHASE3_REPORT.md`
- `.parallel-implement/deploy-phase3/DEFECTS.md`

Removed:
- `core/entrypoint_checks.c`
- `core/entrypoint_checks.h`
- `plugins/opencode/brave-search/brave_search_entrypoint_check.c`

Modified:
- `BUILD.bazel` — removed root `entrypoint_checks` `cc_library` and `rules_cc` load; removed root `plugin_index` load since the target moved to `plugins/BUILD.bazel`. Updated `harness_opencode_arm64_deployment` `pkg_tar` to include `deploy` (0755), `plugins/index.json`, five `plugins/<name>.tar.gz` archives, `config/direnv/direnv.toml`, `config/cortexkit/magic-context.jsonc`, and existing `BUILD-INFO.txt` + image `tarball.tar`; default file mode 0644. Removed old root `magic-context.jsonc` mapping.
- `core/opencode_entrypoint.c` — removed `entrypoint_checks.h` include, `first_failed_entrypoint_check` lookup/failure block, and unused `check_prefix`/`failure_reason`; preserved NativeLink rc write, magic-context storage seeding, CPU limit export, `/bin/opencode` exec, and exit 127 on exec failure. Updated file header comment.
- `core/BUILD.bazel` — removed `entrypoint_checks` `cc_library`, removed `:entrypoint_checks` and `//:entrypoint_checks` deps from `opencode_entrypoint`, removed now-unused `cc_library` load.
- `plugins/opencode/brave-search/BUILD.bazel` — removed `entrypoint_check` `cc_library` and `rules_cc` load; kept `brave_search_deploy_check` unchanged.
- `core/opencode_image_test.go` — removed the obsolete test step asserting the C entrypoint refuses to start without `BRAVE_API_KEY` (the check mechanism was removed; Brave Search now lives in Rust deploy checks). Image layout / mount layout assertions were not changed.
- `tools/plugin_index/main.go` — added support for `NAME=ARCHIVE_NAME=ARCHIVE_PATH` specs while preserving existing `NAME=ARCHIVE` (basename) behavior; validates archive name via `cleanArchivePath`.
- `tools/plugin_index/main_test.go` — added `TestBuildIndexExplicitArchiveName`.
- `rules/deploy.bzl` — `plugin_index` rule now passes `NAME=NAME.tar.gz=ARCHIVE_PATH` so the generated index `archive` field matches the deployment tar path `plugins/<name>.tar.gz`.

## Deployment tar contents

`harness_opencode_arm64_deployment.tar.gz` (produced at `bazel-out/aarch64-fastbuild/bin/harness_opencode_arm64_deployment.tar.gz`):

```
drwxr-xr-x config/
drwxr-xr-x config/cortexkit/
drwxr-xr-x config/direnv/
drwxr-xr-x plugins/
-rw-r--r-- plugins/index.json
-rw-r--r-- plugins/current-time.tar.gz
-rw-r--r-- config/direnv/direnv.toml
-rw-r--r-- plugins/count-deepseek-tokens.tar.gz
-rw-r--r-- config/cortexkit/magic-context.jsonc
-rw-r--r-- BUILD-INFO.txt
-rw-r--r-- plugins/magic-context.tar.gz
-rw-r--r-- tarball.tar
-rw-r--r-- plugins/no-bash-contract.tar.gz
-rw-r--r-- plugins/direnv.tar.gz
-rwxr-xr-x deploy
```

- `plugins/index.json` is valid JSON, entries sorted by plugin name: `count-deepseek-tokens`, `current-time`, `direnv`, `magic-context`, `no-bash-contract`; each `archive` matches an existing `plugins/<name>.tar.gz` entry.
- No root `magic-context.jsonc`; config files are under `config/`.
- `BUILD-INFO.txt` and image tarball `tarball.tar` remain at root.
- No legacy flat plugin archive targets are referenced by the deployment tar.

## Verification

1. Build (exit 0):
   ```
   bazel build --workspace_status_command=/bin/true \
     //deploy/... //rules/... //tools/plugin_index/... \
     //plugins/opencode/... //core/... \
     //:harness_opencode_arm64_deployment
   ```
   Result: `Build completed successfully` (49 targets). Note: `//plugins:plugins_index` is pulled in transitively by the deployment target; a follow-up build with `//plugins:plugins_index` explicitly added also passed (50 targets).

2. Deploy/plugin-index tests (exit 0):
   ```
   bazel test --workspace_status_command=/bin/true \
     //deploy/... //tools/plugin_index/... --test_output=errors
   ```
   Result: `//deploy:deploy_test PASSED`, `//tools/plugin_index:plugin_index_test PASSED` (explicit archive-name test ran fresh and passed).

3. Image test (exit 0):
   ```
   bazel test --workspace_status_command=/bin/true \
     //core:opencode_image_test --nocache_test_results
   ```
   Result: `//core:opencode_image_test PASSED`.

4. Tar inspection:
   ```
   tar -tzvf bazel-bin/harness_opencode_arm64_deployment.tar.gz | sort
   ```
   Verified all expected entries/modes above. (During later invocations the `bazel-bin` convenience symlink pointed at a different configuration directory; the same tar was inspected at `bazel-out/aarch64-fastbuild/bin/harness_opencode_arm64_deployment.tar.gz`.)

5. End-to-end deploy smoke test:
   - Extracted the deployment tar (excluding `tarball.tar`) into a temp root and ran the deployed `deploy` binary.
   - With `BRAVE_API_KEY` unset: exit 1, logged `check brave-search: BRAVE_API_KEY is not set`, `check containerd: ok`, `1 deploy check(s) failed`.
   - With `BRAVE_API_KEY=test`: exit 0, `all 2 deploy check(s) passed`, `deploy complete: 5 plugin(s) staged, 2 check(s) passed`.
   - Staged plugin dirs: `count-deepseek-tokens`, `current-time`, `direnv`, `magic-context`, `no-bash-contract`.
   - Staged config files: `config-out/cortexkit/magic-context.jsonc`, `config-out/direnv/direnv.toml`.

## Remaining work (Phase 4)

- Remove legacy flat image plugin tar targets/layers and update `core/BUILD.bazel`/image test to the new per-plugin mount layout.
- Update magic-context entrypoint path from `opencode-magic-context` as planned in Phase 4.
- Legacy targets intentionally remain so the current image still builds/tests green.
