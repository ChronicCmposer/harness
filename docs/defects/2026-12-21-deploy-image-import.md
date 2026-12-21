# Harness deploy image-import defect log

Date: 2026-12-21
Repository: `/var/lib/opencode/dev/harness` (branch `main`, Bazel 9.3.3, bzlmod-only, linux/aarch64)
Scope: Phases 01–04 of the Harness deploy image-import plan. Phase 01 extracts
the shared bounded process runner from `deploy/playwright_check.rs` into
`deploy/process.rs` with no behavior change.

## Phase 01 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| — | — | — | — | — | No defects found in Phase 01 scope. | No action required. |

No defects were found in Phase 01 scope. Checked: `deploy/process.rs` contains
`RunOutput`, `success`, `status_suffix`, `describe_streams`, `run_bounded`,
process-group termination, stdout/stderr readers, the 1 MiB `MAX_CAPTURE_BYTES`
cap, the 2-second `READER_GRACE`, and timeout handling exactly as previously in
`deploy/playwright_check.rs`; no duplicate runner implementation remains in
`deploy/playwright_check.rs`; `drains_large_output_and_kills_surviving_descendants`
moved to `deploy/process.rs` while `Preflight`-specific tests stayed in place;
`process.rs` is listed in both `deploy_binary.srcs` and `deploy_test.srcs` and
declared in `deploy/tests.rs`; `bazel test //deploy:deploy_test
--nocache_test_results`, `bazel build //deploy:deploy`, and `git diff --check`
all pass; no Starlark comments, new `.sh` scripts, or secrets were introduced.

## Phase 02 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| P02-01 | low | build hygiene | fixed | `bazel build //deploy:deploy` warned `unused import: Path` at `deploy/playwright_check.rs:3` | Phase 01 left `std::path::Path` imported in the binary target where only tests use it. | Scoped the import to `PathBuf` in the module and added `use std::path::Path` in the test module; warning-free rebuild passes. |

Phase 02 checked `deploy/image_import.rs` boundary validation (both archives
validated before any `ctr` spawn), error-path clarity (archive path, command,
status, trimmed captured streams, spawn/timeout reasons), bounded 600-second
per-archive timeout through `deploy/process.rs::run_bounded`, deterministic
shim-based tests covering success order, missing/non-file archive, non-zero
exit, missing executable, and timeout, and module wiring in
`deploy_binary.srcs`, `deploy_test.srcs`, and `deploy/tests.rs`. No other
defects found.

## Phase 03 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| — | — | — | — | — | No defects found in Phase 03 scope. | No action required. |

No defects were found in Phase 03 scope. Checked consistency between
`deploy/playwright_check.rs` remediation messages, its message assertions, and
the `deploy/README.md` / `docs/opencode-config-migration.md` descriptions:
missing-tag errors now state that deploy imports `opencode-container.tar` and
`playwright-container.tar` before `playwright` runs and direct the operator to
`ctr images ls -q` plus the `images` check output/errors; browser smoke
failure/timeout messages remain distinct and no longer recommend manual
`ctr images import`; no stale operator-import instruction remains in the files
in scope; README steps are numbered 1–9; no Starlark comments, new `.sh`
scripts, or secrets were introduced. `bazel test //deploy:deploy_test
//tools/lint/starlark:no_comments //tools/lint:no_sh --nocache_test_results`
and `git diff --check` pass.

## Phase 04 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| P04-01 | medium | test fixture | fixed | `bazel test //core:opencode_mount_test --nocache_test_results` failed: `check images: missing container image archive: .../deployment/opencode-container.tar`, `1 deploy check(s) failed`, `deploy failed while staging mounted plugins/config` | The new `images` check validates both deployment image archives before invoking `ctr`, but the `opencode_mount_test` deployment fixture staged no `opencode-container.tar` or `playwright-container.tar`; the integration test therefore failed once the check was registered. | Added placeholder `opencode-container.tar` and `playwright-container.tar` files to the test deployment fixture in `core/opencode_mount_test.go`; the existing `ctr` shim handles `images` and the test passes again. Reran the full Phase 04 targeted suite: all 5 targets pass. |

Phase 04 checked the full Phase 01–03 diff plus the fixture fix: targeted
suite (`//deploy:deploy_test`, `//core:opencode_mount_test`,
`//core:opencode_image_test`, `//tools/lint/starlark:no_comments`,
`//tools/lint:no_sh`) all pass; both deployment archives build; the OpenCode
archive contains `deploy`, `opencode-container.tar`, and
`playwright-container.tar` with the extracted `deploy` byte-identical to
`bazel-bin/deploy/deploy` and `deploy --help` working; `git diff --check` is
clean; no new repository `.sh` scripts, no Starlark `#` comments, and no
secrets in the diff. No other defects found.

## Post-release deployment finding (2026-12-21)

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| P05-01 | High | containerd image names | resolved | Post-release `deploy` output: `check playwright: missing required container image tag(s) after deploy image import: harness/opencode:latest, harness/playwright:latest`; the `images` check succeeded and `1 deploy check(s) failed`. The deployment tarballs contain Docker-format `manifest.json` with `RepoTags: ["harness/opencode:latest"]` / `["harness/playwright:latest"]`. | Containerd's Docker archive importer normalizes Docker references and adds the `docker.io/` prefix (`harness/opencode:latest` becomes `docker.io/harness/opencode:latest`), while `ctr run` performs an exact `ImageService().Get(ref)`. The preflight check and systemd units used the unqualified names, so import succeeded but the post-import image list and container start could not match. | Reused the Strimserver `tag_short_image` pattern: after each import, `deploy/image_import.rs` resolves the stored normalized reference from `ctr images ls -q`, runs `ctr images tag --local --skip-reference-check --force <stored_ref> <short_ref>` with a portable `ctr images tag --force` fallback, and verifies the literal short tag is visible via `ctr images ls -q`. Unit/systemd/repo-tag identifiers remain unprefixed (`harness/opencode:latest`, `harness/playwright:latest`); docs and shim tests cover the alias step. Historical defect entries were left unchanged. |
| P05-02 | High | systemd/mounts | resolved | `harness-opencode.service` failed at 2026-12-21T01:07:51 with `PlatformError: Unknown: FileSystem.writeFile (/config/opencode/service.json.22.tmp)` and `EROFS: read-only file system, open '/config/opencode/service.json.22.tmp'`. The unit mounted `/var/lib/opencode/config` at `/config` with `options=rbind:ro`. | OpenCode writes `/config/opencode/service.json` under `XDG_CONFIG_HOME=/config` at startup; the read-only `/config` mount prevented startup rather than merely degrading a feature. | Changed the unit mount to read-write `options=rbind`, updated `deploy/README.md` and `docs/opencode-config-migration.md`, and extended `core/opencode_mount_test.go` to require the writable mount line and reject `rbind:ro`. Historical entries were left unchanged. |
