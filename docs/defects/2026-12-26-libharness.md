# Defect Log — libharness shared framework config and bootstrap

Format: `H<phase>-NN` entries for harness phases, with severity (`Critical`/`High`/`Medium`/`Low`/`Info`), category, status (`open`/`fixed`/`deferred`/`blocked`), evidence, description, and resolution or next step. Open `Critical` or `High` defects block the next phase. Append entries; never rewrite historical entries.

## Phase H1 — Shared framework config and bootstrap extraction — 2026-12-27

No defects found. Checked shared `config_file` API compatibility, harness_cli full 16-field schema/defaults/error messages and public test outcomes, no duplicated bootstrap behavior, token redaction in debug/errors, comment-free sources, ownership/modes (`999:992`, files `0660`), dependency-closure queries, Starlark lint, focused framework/harness config tests, and the libpython link guard.

Verification note (not a code defect): the full phase command `bazel test //core/framework/... //core/harness_cli/... --nocache_test_results --test_output=errors` was environment-blocked only for libpython-linked targets (`session_test`, `harness_cli`, `e2e_test`): the static link action exited with `clang++: error: unable to execute command: Killed` even with `--jobs=1` (available host memory about 3.2 GiB, no swap). All 24 non-blocked tests passed, including every `//core/framework/...` target (`config_file_test` etc.) and all harness_cli light tests including `config_test`; details are recorded in the synchronized hue-lights plan.
