# Starlark lint reorganization — report

## Summary

Pure file-reorganization of the Starlark lint tooling. Files were moved/renamed,
references and BUILD wiring updated, and no behavior was changed. The old
`tools/lint/testrunner/` package was consolidated into `tools/lint/starlark/`.
All build, test, verify, formatting, discovery, and negative-test gates pass.

Nothing was staged or committed. Unrelated uncommitted changes in the worktree
were preserved (no `git checkout/reset/stash/clean`).

## Old → new paths

| Old path | New path |
|---|---|
| `tools/lint/testrunner/main.go` | `tools/lint/starlark/runner.go` |
| `tools/lint/testrunner/main_test.go` | `tools/lint/starlark/runner_test.go` |
| `tools/lint/discover.bzl` | `tools/lint/starlark/discover.bzl` |
| `tools/lint/starlark_lint.bzl` | `tools/lint/starlark/lint.bzl` |
| `tools/lint/testrunner/BUILD.bazel` | deleted (`rm`), then empty `tools/lint/testrunner/` removed via `rmdir` |

File contents were not altered.

## Reference / BUILD changes

- `tools/lint/starlark/BUILD.bazel`: kept `no_comments` / `no_comments_test`;
  added `go_binary(name = "lint_test_runner", srcs = ["runner.go"], visibility = ["//tools/lint:__pkg__"])`
  and `go_test(name = "lint_test_runner_test", size = "small", srcs = ["runner.go", "runner_test.go"])`.
  No deps (stdlib only).
- `tools/lint/BUILD.bazel`:
  - `load("//tools/lint:starlark_lint.bzl", ...)` → `load("//tools/lint/starlark:lint.bzl", ...)`
  - `runner = "//tools/lint/testrunner:lint_test_runner"` → `runner = "//tools/lint/starlark:lint_test_runner"`
- `MODULE.bazel`: `use_repo_rule("//tools/lint:discover.bzl", ...)` →
  `use_repo_rule("//tools/lint/starlark:discover.bzl", ...)`.
- Repo-wide grep (excluding `bazel-*`, `.parallel-implement`, `.git`) for
  `starlark_lint.bzl`, `tools/lint/discover.bzl`, `testrunner`, and
  `lint_test_runner` after the edits returned no live references (grep exit 1).

## Verification

| # | Command | Exit |
|---|---|---|
| 1 | `bazel build //... --noshow_progress --color=no --curses=no` | 0 |
| 2 | `bazel test //third_party/... //core/... //tools/... --noshow_progress --color=no --curses=no --nocache_test_results` | 0 (34/34 pass) |
| 3 | `bazel run //tools:verify --noshow_progress --color=no --curses=no` | 0 |
| 4 | `gofmt -l tools/lint/starlark/` | 0 (empty output) |
| 5 | discovery map vs on-disk set (`diff` of sorted lists) | 0 (identical) |
| 6 | gate actions / manifest / verdicts | 74 actions, 74 manifest lines, 0 non-zero verdicts |
| 7 | negative test, then restore + re-run | negative exit 3 with both FAILs; restored byte-identical; re-run PASS exit 0 |

### Discovery coverage

- Generated map (`@starlark_lint_files//:map.bzl`) `path` entries: **74**.
- On-disk set (`*.bzl`, `BUILD.bazel`, `MODULE.bazel`, excluding `./bazel-*`,
  `./.git`, and dot-dirs): **74**.
- `diff` between the two sorted lists: identical (exit 0).
- The count dropped 75 → 74 because the removed
  `tools/lint/testrunner/BUILD.bazel` was itself previously discovered/linted.

### Gate integrity

- `bazel aquery 'mnemonic("StarlarkLint", //tools/lint:no_comments)'` reports
  **74** `StarlarkLint` actions — one per discovered file.
- `no_comments.manifest` has **74** lines.
- Every manifest-referenced `.exit_code` exists and equals `0`.

## Negative test

Appended `# temp violation one` to `tools/lint/starlark/discover.bzl` and
`# temp violation two` to `tools/lint/starlark/lint.bzl`; ran
`bazel test //tools/lint:no_comments --nocache_test_results --test_output=all ...`.

- Exit code: **3**.
- Both original paths reported:
  - `FAIL: tools/lint/starlark/discover.bzl`
  - `FAIL: tools/lint/starlark/lint.bzl`
- Both files restored from pre-test copies and verified byte-identical with
  `cmp`; re-running the gate passed (exit 0).

## Behavior unchanged

Only paths, target wiring, and load references changed. Rule logic
(`lint.bzl`), discovery logic (`discover.bzl`), and Go runner/no-comments
sources were moved verbatim. Build/test/verify behavior is identical; the only
observable difference is the discovery count dropping by one due to the
deleted `testrunner/BUILD.bazel`.
