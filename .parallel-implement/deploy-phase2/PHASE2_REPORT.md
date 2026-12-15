# Phase 2 Report — Deploy Pipeline Wiring + Per-Plugin Archives

## Files changed / created / removed

Created:
- `deploy/pipeline.rs` — deployment pipeline orchestration, index verification, plugin/config staging, check runner, and lightweight unit tests.
- `core/direnv.toml` — moved from `plugins/opencode/direnv/direnv.toml`.
- `.parallel-implement/deploy-phase2/PHASE2_REPORT.md`
- `.parallel-implement/deploy-phase2/DEFECTS.md`

Renamed:
- `plugins/opencode/current-time/current-time.ts` → `plugins/opencode/current-time/index.ts`
- `plugins/opencode/direnv/direnv.ts` → `plugins/opencode/direnv/index.ts`
- `plugins/opencode/no-bash-contract/no-bash-contract.ts` → `plugins/opencode/no-bash-contract/index.ts`
- `plugins/opencode/count-deepseek-tokens/count_deepseek_tokens.ts` → `plugins/opencode/count-deepseek-tokens/index.ts`

Removed:
- `plugins/opencode/direnv/direnv.toml` (moved to `core/direnv.toml`).

Modified:
- `deploy/main.rs` — parses CLI, initializes logging, logs errors through the custom logger, runs `pipeline::stage_deployment`, builds `DeployContext`, runs `registered_checks()` via `pipeline::run_checks`, logs completion summary. Removed stderr `eprintln!` error path.
- `deploy/pipeline.rs` — added in this phase.
- `deploy/BUILD.bazel` — added `pipeline.rs` to `deploy` and `deploy_test`.
- `deploy/tests.rs` — included `pipeline.rs`; removed staged `#[allow(dead_code)]` annotations (made test aggregator modules `pub` instead).
- `deploy/sha256.rs` — gated test-only `digest_hex`/`digest_bytes` with `#[cfg(test)]` so production build is warning-free.
- `deploy/staging.rs` — gated test-only `has_text_conflicts` with `#[cfg(test)]`.
- `deploy/cli.rs` — retained Phase 1 CLI helpers with targeted `#[allow(dead_code)]` (unused in production paths).
- `rules/deploy.bzl` — removed staged `#[allow(dead_code)]` line from generated deploy module declarations.
- `plugins/opencode/current-time/BUILD.bazel`, `direnv/BUILD.bazel`, `no-bash-contract/BUILD.bazel` — legacy `*_plugin_tar` now maps renamed `index.ts` to the old flat image path; added root-relative `*_plugin_archive` tar.gz targets.
- `plugins/opencode/count-deepseek-tokens/BUILD.bazel` — legacy plugin tar updated for renamed source; added `count_deepseek_tokens_plugin_archive` with TS, Python tools, and tokenizer package; renamed legacy source reference in plugin tar.
- `plugins/opencode/count-deepseek-tokens/index.ts` — default script path changed to `/config/opencode/plugins/count-deepseek-tokens/count_tokens.py`; kept `/opt/cpython/bin/python3.15` and existing env overrides/behavior.
- `plugins/opencode/magic-context/BUILD.bazel` — added `magic_context_plugin_archive` combining upstream package tree at archive root, `node_modules/onnxruntime-node/**` + `node_modules/onnxruntime-common/**`, and `models/Xenova/all-MiniLM-L6-v2/**`; excludes `magic-context.jsonc` and top-level plugin dir.
- `core/BUILD.bazel` — added `direnv.toml` to `exports_files`; legacy `direnv_config_tar` reads `//core:direnv.toml` and still installs at `config/direnv/direnv.toml`.

## Implementation summary

- `pipeline::stage_deployment` now performs the settled deployment pipeline:
  1. `create_dir_all` for plugin and config dirs; logs canonical/resolved paths.
  2. Loads `<deployment_root>/plugins/index.json` using `index::parse_index`.
  3. Verifies every entry: safe plugin name, safe relative archive/index paths (rejecting traversal), archive canonical path stays under `plugins/`, SHA-256 matches via `sha256::digest_file`, duplicate plugin names rejected, and every top-level `plugins/*.tar.gz` file is listed in the index.
  4. Processes entries in sorted deterministic order: extracts each archive into staging temp dir, compares non-directory paths with `archive::compare_sorted_paths`, stages extracted tree into `<plugin_dir>/<plugin_name>/`.
  5. Stages `<deployment_root>/config` into `<config_dir>` when present; skips when absent, fails clearly if present but not a directory.
  6. Resolves all text conflicts via `Stager::resolve_text_conflicts` before any destination writes, then applies via `Stager::apply`.
- `pipeline::run_checks` rejects duplicate check IDs, runs every registered check even when some fail, logs each result, returns nonzero error if any failed, and logs success summary.
- All errors propagate to `main`, which logs through the custom logger in the settled `<RFC3339 UTC> harness: <message>` stdout format and exits nonzero.
- Per-plugin archives use `extension = "tar.gz"`, mode `0644`, plugin-root-relative paths, no top-level plugin directory, and no config files. Legacy flat targets remain for the existing image.

## Verification

1. Build (exit 0):
   ```
   bazel build --workspace_status_command=/bin/true \
     //deploy/... //rules/... //tools/plugin_index/... \
     //plugins/opencode/... //core/...
   ```
   Result: `Build completed successfully` (50 targets). Note: the handoff command's `//core:...` target pattern was rejected by Bazel as `no such target '//core:...'`; `//core/...` was used to build all core targets.

2. Deploy/plugin-index tests (exit 0):
   ```
   bazel test --workspace_status_command=/bin/true \
     //deploy/... //tools/plugin_index/... --test_output=errors
   ```
   Result:
   - `//deploy:deploy_test` PASSED (28 unit tests, including 5 new pipeline tests).
   - `//tools/plugin_index:plugin_index_test` PASSED.
   A fresh non-cached `deploy_test` run confirmed 28 passed, 0 failed.

3. Image test (exit 0):
   ```
   bazel test --workspace_status_command=/bin/true \
     //core:opencode_image_test --nocache_test_results
   ```
   Result: `//core:opencode_image_test PASSED`.

4. End-to-end deploy executable smoke test (expected check failure due host env):
   - Built a temp deployment root with `plugins/current-time.tar.gz` and generated `plugins/index.json`.
   - Ran `bazel-bin/deploy/deploy --deployment-root <tmp> --plugin-dir <tmp>/out-plugins --config-dir <tmp>/out-config`.
   - Logs showed resolved dirs, installed `out-plugins/current-time/index.ts`, ran both checks (`brave-search` failed due missing `BRAVE_API_KEY`, `containerd` ok), and exited nonzero with summary `1 deploy check(s) failed`.

## Archive listings summary

All archives checked with `tar -tzvf` and verified mode `0644` for files:

- `current_time_plugin_archive.tar.gz`: 1 entry — `index.ts`.
- `direnv_plugin_archive.tar.gz`: 1 entry — `index.ts` (no `direnv.toml`).
- `no_bash_contract_plugin_archive.tar.gz`: 1 entry — `index.ts`.
- `count_deepseek_tokens_plugin_archive.tar.gz`: 9 entries — `index.ts`, `__init__.py`, `count_tokens.py`, `count_tokens_in_files.py`, `deepseek_tokenizer/{__init__.py,py_tokenizer.py,tokenizer.json,tokenizer_config.json}` plus directory entry `deepseek_tokenizer/`.
- `magic_context_plugin_archive.tar.gz`: 2050 entries — root files `LICENSE`, `NOTICE`, `README.md`, `package.json`; `dist/v2/**`; `node_modules/onnxruntime-node/**` (26 entries), `node_modules/onnxruntime-common/**` (198 entries), and other upstream runtime node_modules; `models/Xenova/all-MiniLM-L6-v2/{config.json,tokenizer.json,tokenizer_config.json,onnx/model_quantized.onnx}`; no `magic-context.jsonc`, no top-level plugin directory.
- Legacy `direnv_config_tar` still contains `config/direnv/direnv.toml` (173 bytes) read from `//core:direnv.toml`.

## Remaining items

- Phase 3/4: wire per-plugin archives + `plugin_index` into the deployment tar, remove legacy flat image plugin layers and old C entrypoint checks, and switch image/plugin host layout to per-plugin directories.
- Legacy flat plugin tars intentionally preserve old image paths by mapping `index.ts` to old filenames so the existing image test keeps passing until Phase 3/4.
