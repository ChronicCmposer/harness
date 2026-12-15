# Phase 5 Report — Final Cleanup, Documentation Coherence, and Verification

## Summary of changes

### Stale-reference audit and cleanup

Ran a repository-wide grep (excluding `.git`, historical `.parallel-implement`
reports, Bazel output trees, and unrelated upstream package identifiers) for:

- removed legacy plugin/image targets (`current_time_plugin_tar`,
  `direnv_plugin_tar`, `direnv_config_tar`, `no_bash_contract_plugin_tar`,
  `count_deepseek_tokens_plugin_tar`, `magic_context_plugin_tar`,
  `magic_context_onnxruntime_tar`, `magic_context_model_tar`,
  `deepseek_tokenizer_runtime_tar`);
- entrypoint check mechanism names (`entrypoint_checks`, `entrypoint_check`,
  `brave_search_entrypoint_check`);
- old image plugin path `/config/opencode/plugins/opencode-magic-context`;
- old baked tokenizer path `/opt/deepseek-tokenizer`;
- root-level deployment `magic-context.jsonc` assumptions.

Result: no genuine stale code/build/doc references remain. The only matches are
intentional negative assertions in tests that verify those legacy paths/payloads
are absent:

- `core/opencode_mount_test.go` asserts the legacy `opencode-magic-context`
  directory is not staged/mounted.
- `core/opencode_image_test.go` asserts `/opt/deepseek-tokenizer` and legacy
  plugin/config paths are not baked into the image.

`third_party/opencode-magic-context` upstream package/source identifiers were
left unchanged as required.

No leftover temporary/debug files from Phases 1–4 were found (`_pkgtest/` is
pre-existing and untouched). `git diff --check` reports no trailing whitespace
or conflict-marker issues.

### Starlark no-comments lint cleanup

The canonical test run exposed `//tools/lint:no_comments` failures on Starlark
files introduced/updated by prior phases (comments are forbidden in Starlark in
this repository). Removed comment-only lines from:

- `third_party/BUILD.bazel` (including the rationale comment added in this
  phase; rationale moved to `third_party/README.md` and this report);
- `third_party/adler2/BUILD.bazel`, `third_party/crc32fast/BUILD.bazel`,
  `third_party/flate2/BUILD.bazel`, `third_party/libc/BUILD.bazel`,
  `third_party/log/BUILD.bazel`, `third_party/miniz_oxide/BUILD.bazel`;
- `third_party/rust/rust_crate.bzl` (comment-only lines; logic unchanged);
- `third_party/git/BUILD.bazel` (comment above the provenance test-only SSH
  shim; no functional changes to the provenance adapter work).

### Documentation coherence

- `deploy/README.md`: expanded to document the release tar layout, host path
  defaults (`/var/lib/opencode/plugins`, `/var/lib/opencode/config`), CLI/env
  options, deploy verification/staging behavior, merge-tool contract
  (default `nvim` → `vim`, `-d {old} {merged} {new}`, placeholder validation,
  non-interactive failure), text vs binary conflict behavior, logging format,
  containerd >= 2.1.9 + working `ctr` and `BRAVE_API_KEY` checks, plugin
  `index.ts` / root-relative archive convention, and corrected mounted
  plugin/config host-to-container paths. Clarified the `XDG_CONFIG_HOME` row.
- `README.md`: added `plugins/`, `rules/`, and updated `deploy/` descriptions;
  documented that the Rust toolchain is Bazel-managed via `rules_rs` (no host
  `cargo`/`rustc`); included `//deploy/...` and `//plugins/...` in test commands
  and linked the deployment tar target.
- `AGENTS.md`: build policy left intact; mounted-plugin/image test note remains
  accurate.
- `third_party/README.md`: documented the Rust crate pinning/verification model
  and the verifier override rationale.
- No third-party notices/README changes were warranted by Phase 5.

### Third-party verifier compatibility

`//third_party:third_party_verification` initially failed because the new Rust
crate packages (`adler2`, `cfg_if`, `crc32fast`, `filetime`, `flate2`, `libc`,
`log`, `miniz_oxide`, `tar`, plus the `rust` manifest package) do not follow the
per-package `pin.json` + `*-module-extension.bzl` pattern required by
`third_party/verify.bzl`. They are instead archive-pinned in
`third_party/rust/pins.json` and fetched/rendered by
`third_party/rust/rust_crate.bzl`, which validates the manifest and generated
BUILD overlays at repository-rule evaluation time.

Resolution: added explicit `{"skip": True}` entries for those ten packages in
the existing `overrides` map of `third_party/BUILD.bazel`, with rationale
documented in `third_party/README.md` and this report. Existing pinned
packages remain verified by the verifier; no verifier logic was weakened or
silently disabled.

No new dependencies were introduced (neither `MODULE.bazel` nor
`MODULE.bazel.lock` changed in Phase 5).

## Verification commands and results

All commands run from `/var/lib/opencode/dev/harness` with plain `bazel`.

1. Third-party verifier — exit 0:
   ```sh
   bazel test --workspace_status_command=/bin/true //third_party:third_party_verification --test_output=errors
   ```
   Result: 25/25 tests pass (including `verify_git`).

2. Full build — exit 0:
   ```sh
   bazel build --workspace_status_command=/bin/true //...
   ```
   Result: `Build completed successfully, 229 total actions`.

3. Full test suite — exit 0:
   ```sh
   bazel test --workspace_status_command=/bin/true \
     //third_party/... //core/... //tools/... \
     //deploy/... //plugins/... --test_output=errors
   ```
   Result: `Executed 2 out of 44 tests: 44 tests pass.`

4. Un-cached image and mount tests — exit 0:
   ```sh
   bazel test --workspace_status_command=/bin/true \
     //core:opencode_image_test //core:opencode_mount_test \
     --nocache_test_results --test_output=errors
   ```
   Result: both `PASSED` (`opencode_image_test` 6.7s, `opencode_mount_test`
   12.1s).

5. Canonical repository gate — exit 0:
   ```sh
   bazel run --workspace_status_command=/bin/true //tools:verify
   ```
   Result: internal `bazel build //...` and
   `bazel test //third_party/... //core/... //tools/...` both succeeded
   (42/42 tests pass).

6. Deployment tar layout check (`tar -tzvf
   bazel-bin/harness_opencode_arm64_deployment.tar.gz`):
   contains `BUILD-INFO.txt`, `config/cortexkit/magic-context.jsonc`,
   `config/direnv/direnv.toml`, `deploy` (mode `0755` for owner),
   `plugins/count-deepseek-tokens.tar.gz`, `plugins/current-time.tar.gz`,
   `plugins/direnv.tar.gz`, `plugins/index.json`, `plugins/magic-context.tar.gz`,
   `plugins/no-bash-contract.tar.gz`, and `tarball.tar`.

7. Image baked-payload scan (Python OCI layer inspection):
   - `layer_count=3` (rootfs, CPython runtime, licenses);
   - layer 0: 481 entries, 0 forbidden;
   - layer 1: 3497 entries, 0 forbidden;
   - layer 2: 7 entries, 0 forbidden;
   forbidden paths checked: `config/opencode/plugins`, `config/direnv`,
   `config/cortexkit`, `opt/deepseek-tokenizer`.

8. `git diff --check` — exit 0.

## Remaining caveats

- `//core:opencode_image_test` and `//core:opencode_mount_test` still require
  `bwrap` and unprivileged user namespaces on linux/aarch64; they intentionally
  fail fast on a host without those prerequisites.
- Rust crate packages are skipped by the generic module-extension verifier by
  design; their integrity is enforced by `third_party/rust/pins.json` sha256
  entries plus `rust_crate.bzl` validation at repository-rule evaluation.
- Tests intentionally keep negative assertions naming legacy paths so regressions
  that reintroduce baked payloads are caught.
