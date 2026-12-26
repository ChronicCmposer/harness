# Defect Log — Slim `core/harness_cli` test dependency closure

Format: `D-<phase>-NN` entries with severity (Critical/Major/Minor/Nitpick), phase, date, file/line evidence, root cause, fix or disposition, and regression test reference. Critical and Major defects must be closed before the next phase begins.

Appended loop stages use defect IDs `D-08-NN` through `D-12-NN` in `.ralph/20261222T031542Z-harness-cli/defects.md`; this file mirrors the dependency-slimming plan's phases (docs Phases 1–5 = loop Phases 8–12).

## Docs Phase 1 / Loop Phase 8 — 2026-12-22

No defects found. Checked `python_eval_config` extraction, unchanged defaults/validation messages, `python_eval` re-exports, empty `somepath` to `cpython_native`/libpython, focused test results, comment-free sources, and ownership/modes; full entry in `.ralph/20261222T031542Z-harness-cli/defects.md`.

- **D-08-01** — Severity: Minor — Category: Process/Usability — Phase 8 — Date: 2026-12-25 — File/line: `core/tools/python_eval/BUILD.bazel`, `core/tools/python_eval/src/lib.rs` (filesystem metadata) — Root cause: the Phase 8-touched Starlark/Rust files were owner `0:0` mode `0644` in the resumed review, violating the required `999:992`/`0660` file policy. — Fix: applied `chown 999:992` and `chmod 0660`; verified `src/config.rs` and `tests/config_test.rs` match and directories remain `999:992`/`0770`; `git diff --check` and `git status --short` clean. — Status: Closed/Fixed.

## Docs Phase 2 / Loop Phase 9 — 2026-12-22

No defects found. Checked `harness_cli_core`/`harness_cli_session`/umbrella boundaries, build-info and facade re-exports, light-test retargeting, empty light-test paths to libpython/full `python_eval`, retained heavy paths, all 10 harness tests, comment-free sources, and ownership/modes; full entry in `.ralph/20261222T031542Z-harness-cli/defects.md`.

## Docs Phase 3 / Loop Phase 10 — 2026-12-22

- **D-10-01** — Severity: Nitpick — Category: Consistency — Loop Phase 10 — File/line: `core/framework/src/lib.rs:60` — Root cause: removing the re-exported types/wire blocks left a trailing blank line at EOF, causing `git diff --check` to report a whitespace error. — Fix: trimmed the file to a single trailing newline; `git diff --check -- core/framework core/harness_cli` is clean and the full framework/harness test run passes. — Status: Closed/Fixed.

## Docs Phase 4 / Loop Phase 11 — 2026-12-22

No defects found. Checked all `//core/harness_cli:*_test` closures and direct-dependency minimality, the black-box `e2e_test` split and assertion preservation in `session_test`, README target-layout accuracy, empty light-test paths to full framework/`curl_native`/OpenSSL/`python_eval`/`cpython_native`/libpython/umbrella, retained heavy paths, 34/34 focused tests, comment-free sources, and ownership/modes; full entry in `.ralph/20261222T031542Z-harness-cli/defects.md`.

## Docs Phase 5 / Loop Phase 12 — 2026-12-22

- **D-12-01** — Severity: Minor — Category: Consistency — Loop Phase 12 — File/line: `docs/plans/2026-12-22-harness-cli-test-dependency-slimming.md:1-76`, `docs/plans/2026-12-22-harness-cli-test-dependency-slimming-defects.md:1-5` — Root cause: both synchronized analysis-plan documents still showed `status: not-started`, `phase: 1`, all phases `[PENDING]`, and "No defects logged yet" after the appended loop phases 08–11 completed and recorded evidence in `.ralph/20261222T031542Z-harness-cli/`. — Fix: synchronized both files with the completed phase checkboxes, verification evidence, and defect entries (`D-10-01`, `D-12-01`); verification is documentation review plus the final clean focused/repository runs. — Status: Closed/Fixed.
