# Defect Log — video-search browse migration and Playwright image retirement (2026-12-26)

Scope reviewed: `skills/video-search/` (SKILL.md, README, scripts, tests, fixtures,
snippet extractor), `skills/README.md`, root `BUILD.bazel`, `AGENTS.md`, `README.md`,
`MODULE.bazel`/lockfile, `third_party/playwright-browser/`, `core/` build and image
tests, `deploy/` image import/checks/tests, `systemd/` units, and current-behavior
documentation (`deploy/README.md`, `docs/opencode-config-migration.md`).

| ID | Severity | Category | Status | Evidence | Description | Resolution / next step |
|----|----------|----------|--------|----------|-------------|-------------------------|
| H-VS-1 | Minor | build lint / verification gate | fixed | `bazel test //tools/lint/starlark:no_comments --nocache_test_results` first failed at `tools/dot-opencode/stage.bzl:3:1: comments are not allowed`; after removal it passed, and the full canonical test run reported `Executed 117 out of 117 tests: 117 tests pass`. | A pre-existing explanatory comment in `tools/dot-opencode/stage.bzl` violated the repository's Starlark no-comments gate and blocked `//tools:verify` independently of the requested migration. | Removed the three comment lines from `tools/dot-opencode/stage.bzl`; no runtime behavior changed. Re-ran the canonical test suite and `bazel run //tools:verify` successfully. |

No Critical, Major, or Minor defects remain in the video-search browse migration or
Playwright image/unit/pin retirement. The pre-existing `H-VS-1` lint violation was
fixed and verified.

## Review notes

- Video-search page extraction now uses the connected `browse` browser through
  `tools.browse.*` only; `scripts/browse.mjs`, its `package.json`/lockfile, the raw
  browse-steps parser branch, Playwright step/cookie state, and obsolete fixtures are
  removed. The snippet extractor remains `scripts/snippets/yt_results.js` and its
  focused `tests/test_snippet.mjs` coverage was retained (browse-orchestration tests
  were removed).
- The shared Node Playwright client package remains intentionally staged for
  `dnn-latest` and `engineering-blog-trends`; those skills were not modified and still
  require an external `PLAYWRIGHT_WS_ENDPOINT` or local Chromium.
- `harness/playwright` is fully retired from the deployment archive, deploy image
  import/checks, systemd units, Bazel image targets, and the
  `third_party/playwright-browser` pin/module extension; current docs describe manual
  host cleanup without actively deleting existing host state.
- The deploy `images` check now requires/imports/tags only `opencode-container.tar`
  and `harness/opencode:latest`; the OpenCode systemd unit no longer depends on or
  forwards `harness-playwright.service`/`PLAYWRIGHT_WS_ENDPOINT`.

## Verification evidence

- `bazel build //... --noshow_progress` — `Build completed successfully, 431 total actions` (315 targets analyzed).
- `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results --noshow_progress --test_output=summary` — `Executed 117 out of 117 tests: 117 tests pass`.
- `bazel run //tools:verify --noshow_progress` — exited 0; build/lint passed and `Executed 0 out of 115 tests: 115 tests pass` (cached from the full run).
- Focused tests passed: `//deploy:deploy_test`, `//core:rootfs_grep_test`, `//core:opencode_mount_test`, `//core:opencode_image_test`, `//core:opencode_deployment_auth_test` (5/5).
- `skills/video-search`: `python3 -m unittest discover tests` — `Ran 307 tests ... OK (skipped=2)`; `bun test` with a temporary `.test.mjs` alias for `tests/test_snippet.mjs` — `7 pass, 0 fail`; `python3 tests/check_rules.py` — exit 0 (only informational line-budget warnings).
- Deployment archive inspection (`tar -tzf bazel-bin/harness-opencode-arm64-deployment.tar.gz`): no `playwright-container.tar`, no `harness-playwright.service`, no `video-search/scripts/browse.mjs`, and no video-search `package.json`/lockfile entries; shared `skills/node_modules/playwright*` entries remain.
- `git diff --check` — clean.
