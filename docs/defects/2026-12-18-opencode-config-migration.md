# OpenCode config migration defect log

Date: 2026-12-18
Repository: `/var/lib/opencode/dev/harness` (branch `main`, Bazel 9.3.3, bzlmod-only, linux/aarch64)
Scope: Phases 01–08 of the Harness OpenCode follow-up plan — core wrappers/V2
config/Assistant agent, Python symlink/yt-dlp, Brave MCP bundle, skills
migration/Playwright client, Playwright server image, systemd units and deploy
credentials/guidance, deploy preflight/archive/mount tests, and documentation
plus consolidated defect log. Phase-specific scope notes and all defect entries
below are preserved verbatim; the Phase 08 section at the end records the final
documentation review and re-verification.
Tests: Phase 08 re-ran `//deploy:deploy_test`,
`//core:opencode_mount_test`, `//core:opencode_image_test`,
`//core:playwright_image_test`, `//third_party/brave-search-mcp:runtime_test`,
`//third_party:third_party_verification`,
`//tools/lint/starlark:no_comments`, and `//tools/lint:no_sh` with
`--nocache_test_results`, plus archive inspection and docs checks; results are
in the Phase 08 section.

Phase 04 scope: migrate selected skills into repository `skills/`, adapt them
for the container (paths, Python 3.15, Bun/Playwright endpoint, YouTube config,
cache), add pinned `third_party/playwright` packages for `playwright@1.65.1` and
`playwright-core@1.65.1`, and add Bazel packaging targets.

## Phase 04 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D1 | Medium | packaging | resolved | Initial `tar tf bazel-bin/skills/skills_runtime_tar.tar` showed `config/opencode/skills/skills/<skill>/...` for repository files while shared Playwright entries were `config/opencode/skills/node_modules/...`. After changing the `skills_runtime_files` strip prefix to `strip_prefix.from_root("skills")`, `tar tf` shows `config/opencode/skills/ascii-concept-maps/SKILL.md`, `config/opencode/skills/video-search/scripts/browse.mjs`, `config/opencode/skills/README.md`, and `config/opencode/skills/node_modules/playwright/package.json` with no `config/opencode/skills/skills/` entries. | `pkg_files` with `strip_prefix = "/"` kept the workspace `skills/` package prefix for repository sources, producing a double `skills/` path in the deployment config tree. | Resolved by loading `strip_prefix` from `@rules_pkg//pkg:mappings.bzl` and using `strip_prefix.from_root("skills")` for `skills_runtime_files`; rebuilt `//skills:skills_runtime_tar` and `//:harness_opencode_arm64_deployment`, both exit 0. |

No other defects were found in Phase 04 scope. Checked: repo-root `skills/`
contains exactly the ten selected skills and no omitted skills/commands;
`find skills third_party/playwright -name '*.sh'` is empty; no per-skill
`node_modules`, `__pycache__`, `.parallel-implement`, or `channels.txt.lock` is
present; no secrets/OAuth credentials were copied; no migrated skill file
contains `/var/lib/opencode/.config/opencode/skill` or `python3.14`;
`python3 -m py_compile` on all migrated Python files exits 0; `node --check`
and Bun syntax checks on all migrated `.mjs` files exit 0; the video-search
suite passes (`306 tests, OK, skipped=2`), `tests/test_snippet.mjs` passes
(`13 tests`), and `tests/check_rules.py` exits 0 (BUDGET warnings only);
`//third_party:verify_playwright`, `//third_party:third_party_verification`,
`//tools/lint/starlark:no_comments`, and `//tools/lint:no_sh` pass; the shared
Playwright tar contains only `node_modules/playwright` and
`node_modules/playwright-core` at version `1.65.1`; the runtime tar contains
neither tests/fixtures nor per-skill `node_modules`; and the root deployment
archive contains `config/opencode/skills/...` entries. Item-1 files were not
edited and no commit/tag/push/publish was performed.

## Phase 05 review findings

No defects found.

Phase 05 scope: pinned Chrome for Testing `chromium-headless-shell` revision
`1255` (Chrome for Testing `159.0.8154.6`, official arm64 archive, archive and
extracted-binary SHA-256 verified) and the complete Debian bookworm arm64
shared-library closure plus the DejaVu core font set in
`third_party/playwright-browser/`; minimal `//core:playwright_rootfs`,
`//core:playwright_image`, `//core:playwright_tarball`, and
`//core:playwright_image_tar_file` (`harness/playwright:latest`); and
`//core:playwright_image_test`.

Checked: `bazel build //core:playwright_image
//core:playwright_image_tar_file //third_party/playwright-browser/...` exits 0;
`//core:playwright_image_test` passes under bubblewrap and proves `/bin/bun`
runs Bun without caller-supplied `BUN_BE_BUN`, no `node` binary exists in the
image or on its PATH, Playwright imports from
`/opt/playwright/node_modules/playwright/index.mjs` and launches the pinned
`chromium-headless-shell` for a real `page.setContent` content check
(`CONTENT=playwright-ok`, `BROWSER=159.0.8154.6`), and `run-server --host
127.0.0.1 --port <port> --path /` serves the `Running` HTTP endpoint; the image
contains only the headless shell (no full `chromium-1255` tree), no host
Playwright cache paths, and no generated tar/rootfs artifacts in `git status`;
`//third_party:third_party_verification` (including
`//third_party:verify_playwright_browser`), `//tools/lint:no_sh`, and
`//tools/lint/starlark:no_comments` pass; `git diff --check` exits 0; no `.sh`
file was added; and item-1 files were not edited.

## Phase 04 verification follow-up (2026-12-18)

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D2 | Minor | portability/shebang | resolved | Pre-fix `head -1 skills/video-search/scripts/rounds.py` printed `#!python3`; post-fix prints `#!/usr/bin/env python3`. `python3 -m py_compile` succeeds on all migrated Python files and the video-search suite passes (306 tests, OK, skipped=2). | The migrated `rounds.py` shebang `#!python3` is not a valid absolute interpreter path (kernel resolves it as `/python3`), unlike the `#!/usr/bin/env python3` shebangs used by the other migrated scripts. | Changed only line 1 of `skills/video-search/scripts/rounds.py` to `#!/usr/bin/env python3`; docs already invoke it as `python3 scripts/rounds.py`. |

All other Phase 04 verification passed: `bazel build //third_party/playwright/... //skills/...` exits 0; `//third_party:verify_playwright`, `//third_party:third_party_verification`, `//tools/lint/starlark:no_comments`, and `//tools/lint:no_sh` pass (31/31 tests); `node --check` and Bun (`--target=node`, host and pinned OpenCode `BUN_BE_BUN=1`) checks on all migrated `.mjs` files pass; `tests/test_snippet.mjs` passes (13 tests); `tests/check_rules.py` exits 0; `find skills -name '*.sh'` is empty; no `__pycache__`/per-skill `node_modules` remains; the runtime tar contains only `config/opencode/skills/<skill>/...` and `config/opencode/skills/node_modules/{playwright,playwright-core}` at 1.65.1 with no tests/fixtures; and item-1 files were not edited.

## Phase 05 verification follow-up (2026-12-18)

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D3 | Minor | documentation | resolved | Pre-fix `grep -rn "run-server" third_party/playwright-browser/` returned no matches in `README.md`; post-fix the README documents the `harness/playwright:latest` tag, entrypoint, appended `--port <port>` convention, stable paths, env, and self-contained contract. | Task 5.3 requires documenting the `ctr run` entrypoint contract for the Playwright image, but the prior README only described the pinned inputs. | Added a "Playwright server image contract" section to `third_party/playwright-browser/README.md` documenting the entrypoint, appended port argument, stable paths, environment, and no-Node/no-runtime-download guarantees. |

All Phase 05 verification passed: `bazel build //core:playwright_image //core:playwright_image_tar_file` and `//third_party/playwright-browser/...` exit 0; `bazel test //core:playwright_image_test //third_party:third_party_verification --nocache_test_results` passes (30/30 tests); `//core:playwright_image_test` runs the headless shell under bubblewrap with the image PATH and `PLAYWRIGHT_BROWSERS_PATH=/opt/playwright/browsers`, proving Bun mode without caller `BUN_BE_BUN`, no `node` in PATH/image, Playwright import and real page content (`CONTENT=playwright-ok`, `BROWSER=159.0.8154.6`), and the `run-server` HTTP endpoint; `//tools/lint/starlark:no_comments` and `//tools/lint:no_sh` pass; `git diff --check` exits 0; no `.sh` files were added; `bazel-bin/core/playwright_tarball/tarball.tar` is 262 MiB (`274,717,184` bytes) tagged `harness/playwright:latest`; and item-1 files were not edited.

## Phase 06 review findings

No defects found.

Phase 06 scope: repo-root `systemd/harness-playwright.service` and
`systemd/harness-opencode.service`; `deploy --systemd-dir` staging/merge;
encrypted deploy credential creation (`--credential-file`/`--systemd-creds`);
and operator `systemctl` guidance.

Checked: `bazel build //deploy:deploy` exits 0; `bazel test
//deploy:deploy_test --nocache_test_results` passes (35/35 tests), covering
`--systemd-dir` default/override, systemd subtree staging/mode preservation,
text-conflict merge semantics, missing/non-directory systemd subtree handling,
guidance rendering for two/one/no units, fake `systemd-creds` shim argument
verification, `0600` credential/`0700` directory modes, plaintext temp input
deletion, and error paths without secret leakage; a manual deploy run with the
shim confirmed captured stdout/stderr contained no secret values, the credential
file held only ciphertext, and the temp plaintext input was removed;
`systemd-analyze verify systemd/harness-playwright.service
systemd/harness-opencode.service` exits 0 (only unrelated pre-existing host
unit warnings); `//tools/lint/starlark:no_comments` and `//tools/lint:no_sh`
pass; `git diff --check` exits 0; no `.sh` file or plaintext credential file was
added; and item-1 files (`AGENTS.md`, `README.md`,
`docs/defects/2026-12-18-parallel-deployments.md`) were not edited.

## Phase 07 review findings

No defects found.

Phase 07 scope: Playwright deploy preflight (image-tag presence plus bounded
headless browser smoke test), deployment archive wiring for the V2 config,
agent, MCP bundle, skills runtime, systemd units, and Playwright image tar, and
the extended mount/runtime integration test.

Checked: `bazel test //deploy:deploy_test --nocache_test_results` passes (42/42
tests), including pure image-list parsing, missing-tag versus browser-failure
classification, exact `ctr images import` remediation, smoke timeout, missing
`ctr` binary, and fake-ctr shim argument/ordering checks; `bazel build
//:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment
//deploy:deploy` exits 0; `tar -tzf
bazel-bin/harness-opencode-arm64-deployment.tar.gz` contains
`config/opencode/opencode.jsonc`, `config/opencode/agents/assistant.md`,
`config/opencode/mcp/brave-search/index.js`, all selected
`config/opencode/skills/<id>/...` entries, shared
`config/opencode/skills/node_modules/{playwright,playwright-core}`, both
`systemd/harness-*.service` units, `playwright-container.tar`, and all
pre-existing deploy/plugin/config/image/BUILD-INFO entries, while
`harness-deepseek-arm64-deployment.tar.gz` is unchanged; `bazel test
//core:opencode_mount_test //core:opencode_image_test
//core:playwright_image_test --nocache_test_results` passes; the mount test
stages the real config/units through the deploy binary with a shimmed
`systemd-creds`, proves mounted V2 config shape (no V1 `permission`/`tools`/
`disabled_providers` keys), selected skills and omitted skills/commands/tests,
MCP initialize without Node, Python 3.15/yt-dlp from the mounted rootfs, Bun
without caller `BUN_BE_BUN`, `opencode-shell` nice 19 for foreground/nested/
background children with fail-closed invalid `OPENCODE_BASH_NICE` and
inherited-priority semantics for `OPENCODE_BASH_NICE=0`, and browser scripts
using only `PLAYWRIGHT_WS_ENDPOINT` with systemd as the endpoint source;
`//tools/lint/starlark:no_comments` and `//tools/lint:no_sh` pass;
`git diff --check` exits 0; no `.sh` files or secrets were added; item-1 files
(`AGENTS.md`, `README.md`, `docs/defects/2026-12-18-parallel-deployments.md`)
were not edited.

## Phase 01–03 consolidated findings (recorded in Phase 08)

No defects found.

Consolidated from the Phase 01–03 implementation sections of the working tree:
V2 config/Assistant agent and `/bin/opencode-shell`/`/bin/bun` wrappers;
`/usr/bin/python3` symlink and pinned core yt-dlp 2026.12.12 in the OpenCode
image; and the pinned Brave Search MCP 2.2.0 source closure, Bazel-built
single-file bundle, and no-Node runtime test. Phase 08 re-verification:
`//core:opencode_image_test`, `//core:opencode_mount_test`,
`//third_party/brave-search-mcp:runtime_test`, and
`//third_party:third_party_verification` (including `verify_opencode`,
`verify_yt_dlp`, `verify_brave_search_mcp`, `verify_playwright`, and
`verify_playwright_browser`) pass; the mount test proves the V2 config shape,
selected/omitted skills, `/bin/opencode-shell` nice behavior, `/bin/bun`
without caller `BUN_BE_BUN`, `/usr/bin/python3` + yt-dlp, and MCP initialize
with no Node on `PATH`.

## Phase 08 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D4 | Info | environment/bootstrap | resolved (no code change) | `bazel test //third_party/brave-search-mcp:runtime_test //third_party:third_party_verification --nocache_test_results` first exited 127 with `bazel-bin/third_party/workspace-tools/workspace_status: not found`. After running the documented `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status` (exit 0), the same test command passed 30/30. | Transient workspace-status lookpath miss during Phase 08 re-verification; the bootstrap binary is a generated Bazel output, not checked in, and this matches the historical PD-D1 behavior in `2026-12-18-parallel-deployments.md`. | Re-ran after the documented bootstrap; no source change. No open action. |

No other defects found in Phase 08 scope. Checked: migration inventory covers
the global config location, Assistant agent, five commands, ten global skills,
five profile skills, LSP/provider/plugin/MCP/shell settings without secrets;
migration matrix records the exact ten migrated and five omitted skills, no
commands, V2 config/permissions, omitted host-only LSPs/providers/plugins, MCP
bundle replacement, credentials, and the no-new-`.sh` omission of
`video-search/tests/capture_fixtures.sh`; runtime contract matches
`core/opencode.jsonc`, `core/BUILD.bazel`, both `systemd/harness-*.service`
units, `deploy/cli.rs`, `deploy/pipeline.rs`, `deploy/credentials.rs`,
`deploy/playwright_check.rs`, and `deploy/containerd_check.rs`; docs reference
only existing paths/flags/units/targets; `grep` of docs found no literal global
Brave API key value; markdown tables retain the seven-column format with
sequential IDs `OC-D1`–`OC-D4`; historical entries and item-1 files were
preserved; `git diff --check` is clean; `bazel test //deploy:deploy_test
//tools/lint/starlark:no_comments //tools/lint:no_sh --nocache_test_results`
passes 3/3; `bazel test //core:opencode_mount_test
//core:opencode_image_test //core:playwright_image_test
--nocache_test_results` passes 3/3; `bazel build
//:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment
//deploy:deploy` exits 0 and the archive lists the V2 config, agent, MCP
bundle, skills tree, both systemd units, and both image tars; and no `.sh`
files, Starlark comments, plaintext credentials, or commit/tag/push/publish
actions were added.

## Phase 09 review findings

Phase 09 review was performed by a separate read-only sub-agent (`explore`,
delegation `willowy-coral-newt`) using the `code-review` skill across
correctness, security, performance, and style/maintainability layers. All
reported findings were fixed and re-tested; no open defects remain.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D5 | Major | correctness/performance | resolved | Pre-fix `deploy/playwright_check.rs` drained `stdout`/`stderr` only after `try_wait` and killed only the direct child. Post-fix `run_bounded` starts concurrent readers (bounded to 1 MiB capture), places the child in its own process group, and kills the group on exit/timeout. New regression test `drains_large_output_and_kills_surviving_descendants` emits >100 KB on both streams plus a background `sleep 30`; `bazel test //deploy:deploy_test --nocache_test_results` passes (`43 passed; 0 failed`). | A child writing more than the OS pipe buffer could block before exit and be misreported as a timeout, and a surviving descendant holding inherited pipe fds could block the post-exit drain past the timeout. | Rewrote `run_bounded` with concurrent bounded readers, `CommandExt::process_group(0)`, and `libc::kill(-pid, SIGKILL)` cleanup; added `//third_party/libc:libc` to the deploy build/test deps and the large-output/descendant regression test. |
| OC-D6 | Minor | error handling/docs | resolved | Post-fix the smoke spawn/timeout error includes the Re-import guidance naming `ctr images import playwright-container.tar`; `reports_list_failure_and_smoke_timeout` now asserts that remediation and passes in the 43-test `//deploy:deploy_test` run. | The smoke timeout/spawn-error branch omitted the Playwright import remediation promised by `docs/opencode-config-migration.md` and `deploy/README.md`; the timeout test did not catch it. | Added the import remediation and `ctr images ls -q` verification hint to the timeout/spawn error and asserted the remediation in the timeout test. |
| OC-D7 | Minor | documentation | resolved | Post-fix `third_party/playwright-browser/README.md` shows the full `ctr run ... /bin/bun ... run-server --host 127.0.0.1 --port 8931 --path /` command and explains that positional args replace the image entrypoint; `docs/opencode-config-migration.md` states the systemd unit names the full command with `--host`/`--port`/`--path`. | The README example passed only `playwright --port 8931`, which replaces the image entrypoint and cannot run the server; the migration doc said the port was simply appended by the unit. | Corrected both docs to match the systemd unit and `ctr` positional-argument contract. |
| OC-D8 | Minor | security/credential handling | resolved | Pre-fix `save_playlist.py` used `Path.write_text` then `chmod(0o600)` for `token.json` and `pending.json`. Post-fix both use an atomic same-directory temp write created `0600`, fsynced, then replaced; inline import test verified `0600` modes and no leftover temp files; `python3 -m py_compile` exits 0. | Credential/PKCE files could briefly (or after a crash) exist with default umask permissions before the chmod. | Added `write_private(path, content)` using `tempfile.mkstemp`, explicit `0600`, `fsync`, and `os.replace`; routed `save_token` and `save_pending` through it. |
| OC-D9 | Minor | test coverage | resolved | Post-fix `core/opencode_mount_test.go` runs the baseline and `OPENCODE_BASH_NICE=0` wrapper under BusyBox `nice -n 1`, asserts the baseline nice is non-zero, and asserts the wrapper preserves that non-zero inherited value; `bazel test //core:opencode_mount_test --nocache_test_results` passes. | The prior `OPENCODE_BASH_NICE=0` test compared against the test process's default nice 0, so a regression calling `setpriority(..., 0)` could still pass. | Added the relative BusyBox `nice -n 1` non-zero baseline for both probes. |
| OC-D10 | Minor | docs/runtime consistency | resolved | Post-fix a search for `#!/usr/bin/env node` shebangs and `node scripts` usage in `skills/**/*.mjs` finds no matches; `skills/dnn-latest/scripts/collect.mjs` and `skills/engineering-blog-trends/scripts/collect.mjs` use `#!/usr/bin/env bun` and `bun scripts/...` usage, and `browse.mjs` usage says `bun scripts/browse.mjs`. | The Bun-only container image has no Node, but migrated browser scripts still had `#!/usr/bin/env node` shebangs and `node scripts/...` help/usage text. | Updated the two shebangs and all three usage texts to Bun. |
| OC-D11 | Nitpick | documentation | resolved | Post-fix searches of `skills/video-search/README.md`, `third_party/playwright-browser/README.md`, and `third_party/brave-search-mcp/README.md` for `capture_fixtures`, `intended to be archived`, and `Phase 07 can` find no matches: the omitted `.sh` entry is removed and both READMEs describe the landed packaging directly. | The video-search README tree still listed the intentionally omitted `capture_fixtures.sh`, and two third-party READMEs retained stale future-tense phase wording. | Removed the stale tree entry and updated the phase wording to describe the current packaging. |

All Phase 09 fixes were re-verified: `bazel build //...` exit 0 (after the
documented `workspace_status` bootstrap when a prior test configuration left
the convenience symlink pointing at a config without that generated binary;
same behavior as OC-D4, no source change); `bazel test
--nocache_test_results //third_party/... //core/... //tools/... //deploy/...
//plugins/...` exit 0 (46/46 tests); `bazel run //tools:verify` exit 0 (44
cached tests pass); `bazel test //core:opencode_mount_test
//core:opencode_image_test //core:playwright_image_test //deploy:deploy_test
--nocache_test_results` exit 0 (4/4); `bazel test
//tools/lint/starlark:no_comments //tools/lint:no_sh
//tools/lint/c:no_comments --nocache_test_results` exit 0 (3/3);
`git diff --check` exit 0; no `.sh` files added; no secrets found in changed or
new files.

## Phase 04 re-verification findings (2026-12-18)

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D12 | Medium | correctness/fixtures | resolved | Pre-fix `sha256sum skills/video-search/tests/fixtures/rss/UC9rJrMVgcXTfa8xuMnbhAEA.xml` was `f98e8a84…c895` (manifest expects `9adea84e…dc7b`) and `python3 tests/check_rules.py` exited 1 with `fixtures/rss/UC9rJrMVgcXTfa8xuMnbhAEA.xml: sha256 mismatch`. The diff versus the global source showed only trailing whitespace stripped from 108 lines. Post-fix the file matches the global source byte-for-byte (`9adea84e…dc7b`), `python3 tests/check_rules.py` exits 0 (BUDGET warnings only), and the video-search suite still passes (306 tests, OK, skipped=2). | Trailing whitespace was stripped from the migrated real RSS fixture during copying, altering its contents and breaking the fixture MANIFEST checksum gate. | Restored the fixture from `/var/lib/opencode/.config/opencode/skill/video-search/tests/fixtures/rss/UC9rJrMVgcXTfa8xuMnbhAEA.xml`; no source or adaptation changes were needed. |

Note on OC-D12: the restored fixture intentionally contains upstream trailing
whitespace, so `git diff --check` reports trailing-whitespace warnings on those
data lines; this is required to keep the fixture byte-identical to the global
source and to satisfy `tests/fixtures/MANIFEST.md`. No code or documentation
files contain trailing whitespace.

## Phase 05 self-review findings (2026-12-18)

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D13 | Minor | test hermeticity | resolved | Pre-fix `playwrightBwrapArgs` in `core/playwright_image_test.go` passed `HOME`/`PATH`/`PLAYWRIGHT_BROWSERS_PATH`/`XDG_*` via `--setenv` but never cleared the inherited host environment, so a host `LD_LIBRARY_PATH`, `BUN_BE_BUN`, or `NODE_OPTIONS` could leak into the image smoke test. Post-fix the bwrap args include `--clearenv` before the `--setenv` entries; `bazel test //core:playwright_image_test --nocache_test_results` passes, and a manual `bwrap --clearenv` run extracts the image layers and prints `node=NONE`, `BUN=1.4.4`, `CONTENT=playwright-ok`, and `BROWSER=159.0.8154.6`. | The Playwright image smoke test inherited the caller's environment, weakening the "no Node / no host cache" and "Bun mode without global BUN_BE_BUN leakage" guarantees. | Added `--clearenv` to `playwrightBwrapArgs` so the image runs with only its declared `HOME`, `PATH`, `PLAYWRIGHT_BROWSERS_PATH`, and XDG variables. |

## Phase 09 final review findings (2026-12-18)

Final review was performed by a separate read-only sub-agent (`explore`,
delegation `purring-teal-pike`) using the `code-review` skill across
correctness, security, performance, and style/maintainability layers. All
reported findings were fixed and re-tested; no open defects remain.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| OC-D14 | Major | correctness/deployment | resolved | Pre-fix `BUILD.bazel`, `deploy/pipeline.rs`, and the systemd unit staged no `config/opencode/plugins` directory; `core/opencode_mount_test.go` masked this by creating the directory itself before binding. Post-fix `deploy` creates `<config-dir>/opencode/plugins` when the deployment config contains `config/opencode/`, the unit's `ExecStartPre` mkdir includes `/var/lib/opencode/config/opencode/plugins`, and the mount test asserts the directory exists instead of creating it. `bazel test //deploy:deploy_test //core:opencode_mount_test --nocache_test_results` passes (43 deploy tests + mount test). | `harness-opencode.service` bind-mounts the plugin tree over the read-only `/config` mount at `/config/opencode/plugins`; without a pre-existing destination on a fresh host, the read-only bind plus second bind mount can fail to start. | Added the mountpoint creation in `deploy/pipeline.rs` (with a pipeline test assertion), added it to the unit `ExecStartPre`, removed the test workaround, and documented it in `deploy/README.md` and `docs/opencode-config-migration.md`. |
| OC-D15 | Minor | correctness/image | resolved | Pre-fix the OpenCode and Playwright image symlink maps had `/bin` BusyBox applets and `/usr/bin/python3` but no `/usr/bin/env`, while migrated `.mjs`/`.py` scripts use `#!/usr/bin/env ...` shebangs. Post-fix `usr/bin/env` -> `/bin/busybox` is in both `_BINARY_SYMLINKS` and `_PLAYWRIGHT_SYMLINKS`; the mount test's mounted runtime path check includes `/usr/bin/env` and passes, and `//core:opencode_image_test`/`//core:playwright_image_test` pass. | Direct execution of shebang scripts failed with ENOENT even though documented `python3 scripts/...`/`bun scripts/...` invocations worked. | Added the `usr/bin/env` BusyBox symlink to both image rootfs maps and documented it in the migration doc. |
| OC-D16 | Minor | security/error handling | resolved | Pre-fix `save_playlist.py` included raw HTTP error bodies in `ApiError` and printed the full token response dict when `access_token` was missing. Post-fix `_scrub` redacts key/authorization/token/client_secret patterns in error bodies and the refresh error reports only missing-field keys; inline import check printed `SCRUB_OK` (all injected secrets replaced with `[REDACTED]`) and `python3 -m py_compile skills/save-youtube-playlist/save_playlist.py` exits 0. | Credential-bearing error responses or malformed token dictionaries could leak access/refresh tokens to stderr or logs. | Added redaction patterns matching `video-search` `dataapi.py` and stopped formatting the full `granted` dict in refresh errors. |
| OC-D17 | Minor | security/file permissions | resolved | Pre-fix `saveCookies` in `skills/video-search/scripts/browse.mjs` wrote cookie state with default umask permissions. Post-fix it uses `writeFileSync(..., { mode: 0o600 })` plus `chmodSync(statePath, 0o600)`; `node --check skills/video-search/scripts/browse.mjs` exits 0. | Browser cookie state can contain YouTube session cookies and could be world-readable in a shared or host-mounted directory. | Restricted cookie state writes to owner-only mode 0600. |
| OC-D18 | Minor | security/shell quoting | resolved | Pre-fix `rounds.py shell_vars` interpolated raw `final-job.json`/`plan.json` values into single-quoted shell assignments consumed by `eval`. Post-fix `shell_vars` validates the plan and window fields and single-quote-escapes every value with `_shell_quote`; new `test_vars_shell_quotes_window_values` covers a quote/injection payload; video-search suite passes 307 tests (OK, skipped=2). | Hand-edited or stale JSON values could break out of the documented `eval "$(python3 scripts/rounds.py vars --run "$RUN")"` command. | Added plan/window validation and safe single-quote escaping. |
| OC-D19 | Minor | test hermeticity | resolved | Pre-fix shared `bwrapBaseArgs` inherited the host environment without clearing it, and the mount test passed `os.Environ()` to `deploy`. Post-fix it uses `--clearenv` plus explicit image `PATH` and the mount test supplies a minimal deploy environment (`PATH`, `BRAVE_API_KEY`, `HOME`) with no host `OPENCODE_API_KEY`; `//core:opencode_image_test`, `//core:opencode_mount_test`, and `//core:playwright_image_test` pass under `--nocache_test_results`. | Host `OPENCODE_BASH_NICE`, `BUN_BE_BUN`, `PYTHONPATH`, `LD_LIBRARY_PATH`, `NODE_OPTIONS`, or `OPENCODE_API_KEY` could alter or mask image assertions and staged credentials. | Added `--clearenv` and explicit `PATH` to `bwrapBaseArgs`; replaced the deploy test environment with an explicit minimal list. |
| OC-D20 | Minor | test coverage | resolved | Pre-fix the mount test only checked that `permissions` was an array and did not assert the V2 permission rules, provider limits, or MCP environment placeholders, and its MCP initialize ran without `--unshare-net`. Post-fix it asserts the allow/question-deny/`*.env`/`*.env.*` rules, provider context/output limits, `BRAVE_API_KEY={env:BRAVE_API_KEY}` and `BUN_BE_BUN=1`, and runs MCP initialize with `--unshare-net`; `//core:opencode_mount_test --nocache_test_results` passes. | The documented V2 config and no-Node/no-network MCP contract lacked direct assertions in the mounted test. | Added the config assertions and network isolation to the mount test. |
| OC-D21 | Minor | verification/hygiene | resolved | Pre-fix `git diff --check` exited 2 on the restored RSS fixture's intentional trailing whitespace, and untracked `skills/**/__pycache__/*.pyc` appeared after local Python runs. Post-fix `.gitattributes` marks the RSS fixture `-whitespace`, `.gitignore` ignores `__pycache__/` and `*.pyc`, and the generated caches were removed; `git diff --check` exits 0 and `git status --short --untracked-files=all` shows no caches. | The verification command in the docs failed for a required byte-identical fixture, and local Python runs could leave untracked artifacts. | Added the path-specific whitespace attribute and Python cache ignores; removed generated caches. |
| OC-D22 | Nitpick | documentation | resolved | Pre-fix `skills/README.md` listed `plan-review` among "Other global skills". Post-fix it distinguishes the four omitted global skills from the omitted profile skill `plan-review`, matching `docs/opencode-config-migration.md`. | The omitted-skill classification disagreed with the migration inventory. | Corrected the README classification. |

Final re-verification after these fixes: `bazel build //...` exit 0;
`bazel test --nocache_test_results //third_party/... //core/... //tools/...
//deploy/... //plugins/...` exit 0 (46/46 tests); `bazel run //tools:verify`
exit 0 (44 cached tests pass); targeted `bazel test
//core:opencode_mount_test //core:opencode_image_test
//core:playwright_image_test //deploy:deploy_test --nocache_test_results`
exit 0 (4/4); `bazel test //tools/lint/starlark:no_comments
//tools/lint:no_sh //tools/lint/c:no_comments --nocache_test_results` exit 0
(3/3); video-search `python3 -m unittest discover -s tests -q` exit 0 (307
tests, OK, skipped=2); `python3 tests/check_rules.py` exit 0; `python3
-m py_compile` and `node --check` exit 0; `git diff --check` exit 0; no
`.sh` files added; no secrets found in the diff.

Note on OC-D12/OC-D21: the earlier OC-D12 note about `git diff --check` is
retained as historical evidence; the `.gitattributes` exception added in
OC-D21 makes the command pass without altering the fixture bytes.
