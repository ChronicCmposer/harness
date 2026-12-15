# Phase 5 Report — Final Acceptance Audit, Defect Closure, and Full Verification

Date: 2026-12-14/15 (Phase 5 closeout)
Repo: `/var/lib/opencode/dev/harness` — Bazel 9.3.3, bzlmod-only, no `WORKSPACE`.

## 1. Final acceptance matrix

| Requirement / design decision | Evidence | Result |
|---|---|---|
| Five-function C/C++ API unchanged | `third_party/git/provenance/provenance.h:84-88` declares `harness_git_init`, `harness_git_preflight`, `harness_git_stable_commit`, `harness_git_stable_tag`, `harness_git_deinit` | PASS |
| Library never prints; CLI owns stderr | `provenance.c:57-74` error helpers write only caller buffers; remote child diagnostics are redirected to an unlinked temp file (`provenance.c:844-861`), not caller stderr; CLI diagnostics `workspace_status.c:56,63,69,74` | PASS (child diagnostics captured internally) |
| Errors aggregated newline-separated with safe truncation | `provenance.c:301-354` `error_accumulator`/`add_error_line`; small-buffer test `provenance_test.c` lifecycle case; preflight uses it at `provenance.c:1053-1087` | PASS |
| Getters require init + successful preflight; invalidated on failure/deinit | `provenance.c:1096-1118`, cache reset `provenance.c:91-97,1030-1094`; checked in `success_and_reinit`, `dirty_tracked`, `remote_no_remotes`, `lifecycle_and_errors` | PASS |
| `deinit` idempotent; re-init works | `provenance.c:293-299`; `success_and_reinit` calls deinit twice then re-inits repo2 and re-preflights | PASS |
| Local: branch must be `main`, detached HEAD fails | `provenance.c:379-405`; `branch_failures`, `multi_failure_aggregation` | PASS |
| Local: clean worktree incl. untracked non-ignored; ignored allowed; bare vacuous | `provenance.c:544-611` (wt_status tracked + untracked; ignored not counted; bare early return `558-560`); `dirty_tracked`, `untracked_and_ignored`, `bare_repo` | PASS |
| Local: exactly one annotated tag pointing at HEAD; zero/lightweight/multiple fail | `provenance.c:432-522` (`odb_read_object_info == OBJ_TAG`); `tag_failures` | PASS |
| Remote: all configured remotes; at least one required; exactly one fetch URL each | `provenance.c:636-657,970-1028` (`for_each_remote`, `collection.count == 0`, `fetch_url_count != 1`); `remote_no_remotes`, `remote_url_counts` | PASS |
| Remote: `refs/heads/main` at HEAD, `refs/tags/<tag>` at annotated tag object, peeled `^{}` at HEAD | `provenance.c:659-746,910-968`; `remote_missing_main`, `remote_wrong_main`, `remote_missing_tag`, `remote_wrong_tag_object`, `combined_local_remote_failures` | PASS |
| Remote: transport `die()` isolation; all failures aggregated | Fork/pipe/stderr-capture `provenance.c:802-908`; `remote_transport_failure`, `remote_partial_failures`, `combined_local_remote_failures` | PASS |
| Production SSH uses normal Git resolution | `provenance.c:710-717` uses `transport_get`/`transport_get_remote_refs` on configured remote; header `provenance.h:49-52` | PASS |
| Tests use no network/host ssh/host tools | Tests set temp `HOME`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_SSH=<fake_ssh>`, `GIT_SSH_VARIANT=ssh`, `PROVENANCE_FAKE_SSH_GIT=<vendored git>`, `PATH=/nonexistent`, and (Phase 5 fix) `GIT_EXEC_PATH=<vendored git dir>` in both test mains; strace: 0 network syscalls, 0 host `/bin/git` execs | PASS (after P5-D3 fix) |
| Unstamped default: no args emits `STABLE_GIT_TAG v0.0.0` + 40-zero commit without Git access | `tools/workspace_status/workspace_status.c:25-36,85-93`; `unstamped_default` test exact stdout+empty stderr; deployment manifest verified | PASS |
| `--stamped`: init→preflight→getters; full error to stderr and nonzero; no `STABLE_*` on failure; deinit on all paths; unknown arg exit 2 | `workspace_status.c:43-93` (deinit at 57,64,70,75,81; usage returns 2 at 38-41); `stamped_success`, `stamped_dirty_worktree`, `stamped_missing_tag`, `invalid_flag` | PASS |
| `@git` installs ONLY `provenance.c`/`provenance.h` byte-identical; no tests/fake_ssh | `git-module-extension.bzl:347-355` explicit allowlist loop; `third_party/git/BUILD.bazel:10-16` `provenance_sources` only two files; output-base diff of both files → identical; directory has no `fake_ssh`/`provenance_test`; generated BUILD `git_provenance` at lines 149-155 | PASS |
| `//third_party/git:provenance` resolves | `third_party/git/BUILD.bazel:50-54` alias → `@git//:git_provenance`; built by provenance_test/workspace_status | PASS |
| `workspace_status` statically linked to adapter | `tools/workspace_status/BUILD.bazel:5-11` deps on `//third_party/git:provenance`; `file` shows ARM aarch64 statically linked executable | PASS |
| `.bazelrc` default + quoted release lines; bootstrap comment accurate | `.bazelrc:15-22`; `build --workspace_status_command=./bazel-bin/tools/workspace_status/workspace_status`; `build:release --workspace_status_command="./bazel-bin/tools/workspace_status/workspace_status --stamped"`; bootstrap comment matches command 1 | PASS |
| No `.sh` files added; no Rust/rules_rs reintroduced | `git status --porcelain \| grep -E '\.sh$'` → none; grep for `rules_rs`/`rust` in `tools/workspace_status`, `third_party/git/provenance`, `rules/build_info.bzl`, `.bazelrc` → none | PASS |
| No banned helpers in CLI | `grep -n "HARNESS_VENDORED_GIT\|git describe\|fork\|execv\|pipe(\|dirent\|find_vendored" tools/workspace_status/workspace_status.c` → exit 1, no matches | PASS |
| Unrelated dirty/untracked work preserved | `git status --short` still shows pre-existing modified/untracked files; Phase 5 touched only two test files and `provenance-adapter` docs; no checkout/reset/clean run | PASS |
| Manifest generation from stable status | `rules/build_info.bzl:3-24` consumes `ctx.info_file`; `tools/build_info/build_info_writer.go:26-37` writes `GIT_TAG=`/`GIT_COMMIT=`; deployment and publish manifests verified | PASS |

## 2. Verification commands, exit codes, and output snippets

All commands run from `/var/lib/opencode/dev/harness`.

| # | Command | Exit | Result / snippet |
|---|---|---|---|
| 1 | `bazel build --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` | 0 | `Target //tools/workspace_status:workspace_status up-to-date`; `Build completed successfully` |
| 2 | `bazel test --workspace_status_command=/bin/true --test_output=errors --nocache_test_results //third_party/git:provenance_test //tools/workspace_status:workspace_status_test` | 0 | `Executed 2 out of 2 tests: 2 tests pass.`; `--test_output=all` shows 17/17 provenance cases and 5/5 workspace_status cases |
| 3 | `bazel build //:harness_opencode_arm64_deployment //:publish` (default status) | 0 | `Build completed successfully`; generated `BUILD-INFO.txt` and archive |
| 4 | `tar -tzf bazel-bin/harness_opencode_arm64_deployment.tar.gz` | 0 | Contains `BUILD-INFO.txt`, `config/cortexkit/magic-context.jsonc`, `config/direnv/direnv.toml`, `deploy`, `plugins/...`, `tarball.tar` (single nested image archive preserved) |
| 5 | `tar -xOzf bazel-bin/harness_opencode_arm64_deployment.tar.gz BUILD-INFO.txt` | 0 | `GIT_TAG=v0.0.0` / `GIT_COMMIT=0000000000000000000000000000000000000000` |
| 6 | `bazel run //:publish` | 0 | Published `/var/lib/opencode/Downloads/harness_opencode_arm64_deployment.tar.gz`; its `BUILD-INFO.txt` is the same placeholder manifest |
| 7a | `bazel build //...` | 1 | Analysis fails on pre-existing unrelated `//third_party/miniz_oxide:pin.json` referenced by `//third_party:verify_miniz_oxide` (P4-D6). No failure from `third_party/git`, `tools/workspace_status`, `rules/`, or root deployment/publish targets |
| 7b | `bazel build //third_party/git/... //tools/workspace_status/... //:harness_opencode_arm64_deployment //:publish` | 0 | `Found 13 targets... Build completed successfully` |
| 8 | `bazel run //tools:verify` | 1 | Same pre-existing classification: `verify: bazel build failed: exit status 1` due to `//third_party/log:pin.json` referenced by `//third_party:verify_log`. Canonical build policy not modified |
| 9 | `bazel build --config=release --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` | 0 | Release config parses; `.bazelrc` lines 21-22 confirmed default + quoted release. Live `--config=release` was intentionally NOT run against the dirty/untagged harness repo with real SSH remotes |
| 10a | `grep -n "HARNESS_VENDORED_GIT\|git describe\|fork\|execv\|pipe(\|dirent\|find_vendored" tools/workspace_status/workspace_status.c` | 1 | No matches |
| 10b | `git status --porcelain \| grep -E '\.sh$'` | 1 | No `.sh` files |
| 10c | `strace -f -e trace=network,execve` via `--run_under` on both tests | 0 | Tests pass; execve targets only the two test binaries, `workspace_status`, `provenance_fake_ssh`, and the vendored `@git//:git` binary; host `/bin/git` execs: 0; network syscalls: 0 |

Test case output snippet (re-verified after the Phase 5 hermeticity fix):

```
PASS unstamped_default
PASS stamped_success
PASS stamped_dirty_worktree
PASS stamped_missing_tag
PASS invalid_flag
All 5 workspace_status test cases passed.
PASS success_and_reinit
PASS dirty_tracked
PASS untracked_and_ignored
PASS branch_failures
PASS tag_failures
PASS multi_failure_aggregation
PASS lifecycle_and_errors
PASS bare_repo
PASS remote_no_remotes
PASS remote_url_counts
PASS remote_missing_main
PASS remote_wrong_main
PASS remote_missing_tag
PASS remote_wrong_tag_object
PASS remote_partial_failures
PASS remote_transport_failure
PASS combined_local_remote_failures
All 17 provenance test cases passed.
```

### `//...` failure classification detail

`bazel build //...` exited 1 in analysis before building targets:

```
ERROR: /var/lib/opencode/dev/harness/third_party/miniz_oxide/BUILD.bazel: no such target '//third_party/miniz_oxide:pin.json': target 'pin.json' not declared in package 'third_party/miniz_oxide' defined by /var/lib/opencode/dev/harness/third_party/miniz_oxide/BUILD.bazel
ERROR: /var/lib/opencode/dev/harness/third_party/BUILD.bazel:35:23: no such target '//third_party/miniz_oxide:pin.json' ... referenced by '//third_party:verify_miniz_oxide'
```

`bazel run //tools:verify` exited 1 on the same class of pre-existing failure (`//third_party/log:pin.json`, `//third_party:verify_log`). These are P4-D6 (untracked `third_party/*` Rust crate packages from another workstream) and were left untouched.

## 3. Audit/review findings and classifications

Full review of the in-scope files (provenance header/source/tests/fake_ssh, git module extension/BUILD/pin, workspace_status source/test/BUILD, `.bazelrc`, root `BUILD.bazel`, `rules/build_info.bzl`, `build_info_writer.go`, and Phase 1–4 reports) found no open High/Medium production defects in the provenance/workspace-status deliverable. Phase 5 findings are recorded in `DEFECTS.md`:

- **P5-D1 (Medium, documentation gap — resolved):** `PHASE3_REPORT.md` was missing and the expected `P3-D1`–`P3-D7` rows were absent from `DEFECTS.md`. Recreated `PHASE3_REPORT.md` from audited current code and Phase 5 re-verification; reconstructed P3 rows explicitly marked as reconstructed (no historical claims invented).
- **P5-D2 (Info, documentation — resolved):** stale statuses on Phase 1 `D1` and Phase 2 `P2-D3` updated to Resolved (Phase 2 / via P3-D6), preserving historical row text.
- **P5-D3 (Medium, test hermeticity — fixed and verified):** tests were executing host `/bin/git` for Git child subcommands because vendored Git is compiled with `GIT_EXEC_PATH=/bin` and tests only set `PATH=/nonexistent`. Fixed by setting `GIT_EXEC_PATH` to the resolved vendored Git directory in `provenance_test.c` and `workspace_status_test.c`. Strace re-run: 0 host `/bin/git`, 0 network syscalls; all tests pass.
- **P5-D4 (Info, report accuracy — noted):** `PHASE4_REPORT.md`'s archive listing omitted the `config/`, `deploy`, and `plugins/` entries actually present; required `BUILD-INFO.txt`, `magic-context.jsonc`, and single nested `tarball.tar` confirmed correct. No production change.
- **P5-D5 (Info, accepted limitations):** default placeholders (`v0.0.0` / 40 zeros) with no Git access; stamped release requires clean `main`, one annotated tag at HEAD, all remotes synced, and working SSH; live `--config=release` not run (dirty/untagged repo + real SSH remotes); fixed 4096-byte CLI error buffer truncated safely; library child diagnostics use redirected stderr; remote checks rely on Git transport/SSH and POSIX fork/process assumptions.
- **P5-D6 (Info, pre-existing unrelated):** `bazel build //...` and `bazel run //tools:verify` fail on pre-existing `third_party/*` `pin.json` gaps (P4-D6); scoped build passes.
- **P5-D7 (Info, pre-existing unrelated):** unrelated dirty/untracked tree preserved.

High/Medium status check across all phases within scope:
- D1 (Medium) → Resolved in Phase 2.
- P2-D1 (High) → Fixed and verified.
- P2-D2 (Medium) → Fixed and verified.
- P2-D3 (Medium) → Resolved via P3-D6.
- P4-D1 (Medium) → Fixed and verified.
- P4-D2 (Medium) → Fixed and verified.
- P5-D1 (Medium) → Resolved (documentation).
- P5-D3 (Medium) → Fixed and verified.

No open High/Medium defects remain in provenance/workspace-status scope.

## 4. Files changed in Phase 5

- `third_party/git/provenance/provenance_test.c` — added `set_vendored_exec_path()` and called it so `GIT_EXEC_PATH` points at the vendored Git directory (hermeticity fix for P5-D3).
- `tools/workspace_status/workspace_status_test.c` — same hermeticity fix.
- `.parallel-implement/provenance-adapter/DEFECTS.md` — corrected D1/P2-D3 statuses; added reconstructed Phase 3 section and Phase 5 findings P5-D1..P5-D7.
- `.parallel-implement/provenance-adapter/PHASE3_REPORT.md` — recreated (was missing).
- `.parallel-implement/provenance-adapter/PHASE5_REPORT.md` — this report.

**No production code changes were needed:** `provenance.h`, `provenance.c`, `fake_ssh.c`, `git-module-extension.bzl`, `third_party/git/BUILD.bazel`, `workspace_status.c`, `tools/workspace_status/BUILD.bazel`, `.bazelrc`, root `BUILD.bazel`, `rules/build_info.bzl`, and `tools/build_info/build_info_writer.go` were audited and left unchanged in Phase 5.

## 5. Defects resolved/remaining and documentation gaps closed

- Documentation gaps closed: `PHASE3_REPORT.md` recreated; `P3-D1`–`P3-D7` reconstructed; stale statuses updated; Phase 5 findings appended.
- New defect fixed: P5-D3 host Git leak in hermetic tests.
- Remaining items are accepted Info/Low limitations and pre-existing unrelated items (P4-D6/P4-D7/P5-D5/P5-D6/P5-D7); none are open High/Medium defects in scope.

## 6. Final confirmation

- No `.sh` files added; no Rust/rules_rs reintroduced.
- Unrelated dirty/untracked working tree preserved; no `git checkout`, `git reset`, or `git clean` performed.
- Provenance adapter + workspace-status deliverable is complete: strict local/remote preflight, five-function API unchanged, unstamped default and stamped CLI behavior, hermetic tests (17 + 5 cases passing), expected deployment/publish placeholder manifest, and documented accepted limitations.
