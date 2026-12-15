# Starlark lint simplification (Option 1)

## Summary

Replaced the `aspect_rules_lint`-based Starlark comment gate with a small,
custom, hermetic per-file test rule (`starlark_lint_test`) in
`tools/lint/starlark_lint.bzl`. The retained `starlark_files()` discovery macro
and the root `//:starlark_files` aggregate are unchanged, because Bazel cannot
glob across packages. The Go checker (`tools/lint/starlark/no_comments.go`) is
unchanged and remains the actual comment detector.

The new rule creates one `run_shell` action per source file. Each action runs
the tool on exactly one file, captures stdout+stderr into a per-file `.log`,
writes the tool exit code into a per-file `.exit_code`, and always exits 0. A
generated launcher reads every verdict and reports **all** failures (each with
`FAIL: <short_path>` plus its log), unlike the old `lint_test`, which stopped at
the first failure. The rule is reusable for other tools via `tool`/`args`.

## Files created

- `tools/lint/starlark_lint.bzl` — the reusable `starlark_lint_test` test rule.

## Files modified

- `tools/lint/BUILD.bazel` — load/instantiate `starlark_lint_test`; removed the
  `linters.bzl` load and `no_comments_test` call; kept `starlark_files()`.
- `MODULE.bazel` — removed the `aspect_rules_lint` `bazel_dep`. `MODULE.bazel.lock`
  was not hand-edited; Bazel regenerated it on the next build and it now has 0
  `aspect_rules_lint`/`rules_lint` references.

## Files deleted

- `tools/lint/no_comments.bzl`
- `tools/lint/linters.bzl`

## Unchanged (intentionally)

- `tools/lint/starlark_files.bzl`
- `tools/lint/starlark/BUILD.bazel`, `no_comments.go`, `no_comments_test.go`
- Root `BUILD.bazel` aggregate `//:starlark_files`
- The 36 non-root `BUILD.bazel` files calling `starlark_files()`

## Rule behavior

- Attributes: `srcs` (`label_list`, mandatory, `allow_files`), `tool`
  (mandatory, executable, `cfg = "exec"`), and `args` (the built-in test
  `string_list`, default `[]`; see DEFECTS D1).
- Per source: one `ctx.actions.run_shell` action with outputs
  `<name>.verdicts/<src.short_path>.exit_code` and `.log`, invoked as
  `tool [args...] <src>`, via positional `$1..` arguments to avoid quoting bugs.
- The action always exits 0, so no per-file action can fail the build; the test
  launcher alone decides pass/fail.
- Launcher: under `$TEST_SRCDIR/$TEST_WORKSPACE`, reads each verdict; any value
  other than exactly `0` (including a missing verdict, defaulted to `2`) is a
  failure. It prints `FAIL: <short_path>` and the log for every failure, then
  exits nonzero if any file failed.
- Runfiles contain all verdict and log files plus the launcher.

## Verification

| # | Command | Exit code | Outcome |
|---|---------|-----------|---------|
| 1 | `bazel build //... --noshow_progress --color=no --curses=no` | 0 | Build completed successfully |
| 2 | `bazel test //third_party/... //core/... //tools/... --noshow_progress --color=no --curses=no --nocache_test_results` | 0 | 33/33 tests pass, including `//tools/lint:no_comments` |
| 3 | `bazel run //tools:verify --noshow_progress --color=no --curses=no` | 0 | 33/33 tests pass |
| 4 | `grep -rn "aspect_rules_lint\|rules_lint" --include='*.bzl' --include='BUILD.bazel' --include='*.bazel' . \| grep -v '^./bazel-'` | no matches | No remaining references |
| 5 | `grep -c aspect_rules_lint MODULE.bazel.lock` | 0 | Lockfile regenerated cleanly |
| 6 | Linted-set / action count | — | 74 `.exit_code` + 74 `.log`; 74 `StarlarkLint` actions; all verdicts `0`; set exactly equals all 74 current Starlark files |
| 7 | Negative multi-failure fixture: append comments to `starlark_lint.bzl` + `starlark_files.bzl`, then `bazel test //tools/lint:no_comments --nocache_test_results --test_output=all` | 3 | Fails and names BOTH files (`FAIL: tools/lint/starlark_files.bzl` and `FAIL: tools/lint/starlark_lint.bzl`), proving the launcher aggregates all failures |
| 8 | Restore both files, re-run `bazel test //tools/lint:no_comments --nocache_test_results` | 0 | Pass; files byte-identical to pre-fixture state |

### File-count note

The prompt expected the "same 75-file set". The pre-change set was 75 files
(37 `.bzl` + 36 `BUILD.bazel` + root `BUILD.bazel` + `MODULE.bazel`). The
change deletes two `.bzl` files and adds one, so the current set is 74. The
gate's coverage is not reduced: an exact diff of the 74 linted paths against all
74 current `*.bzl`/`BUILD.bazel`/`MODULE.bazel` files (excluding `bazel-*` and
`.parallel-implement`) shows the sets match exactly.

## Dependency footprint

The net reduction in unique Bazel modules is **9** (measured with
`bazel mod graph`: 53 modules before → 44 after). The removed modules are
`aspect_rules_lint`, `aspect_rules_js`, `aspect_tools_telemetry`,
`buildifier_prebuilt`, `diff.bzl`, `rules_buf`, `rules_multirun`,
`rules_multitool`, and `rules_nodejs`. `aspect_bazel_lib` and `jq.bzl` remain
(downgraded) because other dependencies still require them. An earlier draft
cited "~29 modules", which was the size of the aspect subtree rather than the
net reduction; see DEFECTS D11. After removing the `bazel_dep`, the regenerated
lockfile contains zero `aspect_rules_lint`/`rules_lint` references.
