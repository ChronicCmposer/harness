# Defect Log — Harness CLI keyboard decoding, clear/exit commands, and shutdown UX

Format: `D-<phase>-NN` entries with severity (Critical/Major/Minor/Nitpick), phase, date, file/line evidence, root cause, fix or disposition, and regression test reference. Critical and Major defects must be closed before the next phase begins.

Plan: `docs/plans/2026-12-22-harness-cli-keyboard-shutdown-ux.md`. Each phase appends its own section below; never rewrite historical entries.

## Phase 1 — Decoder CSI-u and control-key robustness

No defects found. Checked generic CSI-u/modifyOtherKeys decoding, immediate control-key handling from ground/mid-CSI/mid-UTF-8/mid-paste, bounded paste idle timeout and size-cap recovery, exhaustive editor `KeyEvent::CtrlL` handling, preserved tests, comment-free sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 1 section.

## Phase 2 — Editor clear-screen action and host hook

No defects found. Checked Ctrl+L state preservation across Insert/Normal/Visual/Search and pending states, `EditorAction::Clear` render-state reset before redraw, `\x1b[2J\x1b[H` emission, `LineInput::clear_screen` default no-op keeping non-TTY input paths ANSI-free, preserved Ctrl+C/Ctrl+D behavior, comment-free sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 2 section.

## Phase 3 — REPL `/exit`, `/quit`, and `/clear` commands

No defects found. Checked exact trimmed-line matching before blank-line/`run_turn` dispatch, `/exit`/`/quit` graceful summary and exit `0` for TTY and piped input, `/clear` continuation with no turn/stats/session-history side effects and non-TTY ANSI-free no-op, verbatim pass-through of unknown slash text, deterministic offline tests, comment-free sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 3 section.

## Phase 4 — Framework tool cancellation contract

No defects found. Checked additive default `Tool::execute_cancellable` source compatibility for all existing `impl Tool` sites, registry cancellation-aware dispatch preserving existing `execute`/`execute_raw` behavior, cancellation token threading through guarded and parallel execution, pre-record late-result suppression in sequential and parallel paths with rollback, preserved non-cancelled error and panic-guard behavior, synchronization safety of the shared token, deterministic offline tests, comment-free sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 4 section.

## Phase 5 — `python_eval` cooperative cancellation

No defects found. Checked pre-dispatch cancellation check, shared acquire/release cancellation token propagated to the serialized worker request, worker-thread TLS ownership/restoration of the token, minimal CPython `METH_NOARGS` FFI callable without weakening module restrictions or audit-hook invariants, policy LINE-hook `CancelledError` checks escaping broad `BaseException` handlers, predictable worker usability after cooperative cancellation with unchanged timeout/poison semantics, additive `cancelled` envelope field, deterministic marker-synchronized tests folded into `tool_test` to avoid an extra static `libpython` link, comment-free sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 5 section.

## Phase 6 — Prompt transport cancellation and shutdown feedback

No defects found. Reviewed the curl multi poll loop (50 ms `curl_multi_poll` interval with cancellation and activity/read-timeout checks between polls, RAII detach/cleanup before easy handle cleanup, `CURLMSG_DONE` completion result and multi error classification), preserved streaming/callback/header/body-cap/redaction error semantics, the deterministic loopback stalled-stream cancellation test, one-time stderr shutdown notice via the testable `err` sink with TTY framing/terminal-state preservation, forced-exit `130` without summary/notice, comment-free Rust sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 6 section.

## Phase 7 — Ctrl+C/Ctrl+D shutdown semantics UX

No defects found. Checked the deterministic two-step prompt Ctrl+C state machine (`EditorCore::ctrl_c_armed` flips only on key events, with no wall-clock state): first press cancels the current input line/mode, emits one stderr notice, and stays in the raw-mode read loop; consecutive press returns shutdown and exits gracefully with summary without the signal shutdown notice; other keys, submissions, and completed turns reset the armed state. Verified mode compatibility across Insert/Normal/Visual/Search, Ctrl+D empty-buffer exit vs delete-forward/under-cursor/selection, Ctrl+L preservation, active-turn SIGINT cancellation and force-exit `130` with balanced terminal enter/leave and no summary, docs synchronization, comment-free Rust sources, and ownership/modes (`999:992`, `0660`); verification evidence is in the plan Phase 7 section.

## Phase 8 — Final verification and review before the build_info configPath feature

- `D-08-01` (Minor, Consistency, 2026-12-22): `core/tools/python_eval/BUILD.bazel:83` ended with an extra blank line at EOF after the test-folding edit, failing `git diff --check`. Root cause: the Phase 5 fold into `python_eval_suite_test` left a trailing blank line. Fix: removed the extra trailing newline; no target or runtime behavior changed. Regression check: `git diff --check`.
- `D-08-02` (Nitpick, Consistency, 2026-12-22): `core/tools/python_eval/README.md:290` described the individual test modules as "The targeted tests are" after they were folded into `//core/tools/python_eval:python_eval_suite_test`, which could be read as nonexistent Bazel target labels. Root cause: the Build and test prose was not updated when the targets were folded. Fix: the README now states those tests are modules compiled into the single `python_eval_suite_test` binary, run serially with `--test-threads=1`.
- No Critical or Major defects found. Reviewed Options A/B/C end to end, deterministic coverage, public Tool/CLI contract compatibility, comment-free Rust/Starlark/Go/C sources, no `WORKSPACE`, ownership/modes (`999:992`, `0660`/`0770`), `git diff --check`, docs/plan/defect-log synchronization, and focused/canonical/`//tools:verify` evidence; the only canonical failures are the 4 documented missing-`bwrap` host-prerequisite tests.

## Phase 9 — Build info tool absolute config path

- `D-09-01` (Minor, Failure-mode/Edge, 2026-12-22): `core/harness_cli/tests/e2e_test.rs` `binary_path()` returned the possibly relative `HARNESS_CLI_BIN` path, so the new relative `--config` e2e test that runs the child with `current_dir(temp.path())` failed to spawn with `NotFound` instead of exercising config-path resolution. Root cause: the test helper assumed the test process working directory matched the child working directory. Fix: resolve a relative `HARNESS_CLI_BIN` against the test process working directory so the binary path is absolute before `Command::current_dir` is applied. Regression check: `binary_build_info_reports_absolute_config_path_for_relative_override` passes in the focused suite.
- No Critical, Major, or open defects found. Reviewed canonical absolute `configPath` resolution after successful load/bootstrap for absolute and relative `--config` and XDG/HOME defaults, bootstrap-created config paths, exact `build_info` JSON with version/commit/configPath, unchanged empty-object parameters and error behavior, deterministic no-path internal-caller contract (`configPath` omitted with no env/fs discovery), no config-content or token leakage, comment-free Rust sources, no new third-party crates, ownership/modes (`999:992`, `0660`/`0770`), `git diff --check`, and synchronized plan/defect-log copies.
