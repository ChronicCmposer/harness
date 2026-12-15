# Report — rules_lint `no_comments` plugin

## Summary

Replaced the ad-hoc `rg`-driven `//tools/lint/starlark/lintall` runner with a
hermetic, aspect-based lint plugin built on `aspect_rules_lint` 2.9.1. The
`no_comments` binary is now registered as a rules_lint aspect and gated with a
`lint_test`. Files are linted one per action.

## Changes

### Dependency
- `MODULE.bazel`: added `bazel_dep(name = "aspect_rules_lint", version = "2.9.1")`.
- `MODULE.bazel.lock`: updated by Bazel during the first build (see DEFECTS D3).

### Shared file set
- New `tools/lint/starlark_files.bzl`: `starlark_files()` macro creates a
  `filegroup` over the package's `*.bzl` and `BUILD.bazel`, tagged `starlark`,
  visible to `//` only. `allow_empty = True` was required for packages with no
  `.bzl` file (DEFECTS D1).
- Added `load("//tools/lint:starlark_files.bzl", "starlark_files")` and a
  `starlark_files()` call to all 36 non-root packages that contain Starlark
  files (every directory with a `BUILD.bazel` except the root, plus the new
  `tools/lint` package). The root package does **not** call the macro.
- Root `BUILD.bazel`: replaced the "Intentionally empty" comment with
  `exports_files(["MODULE.bazel"])` and the aggregate `//:starlark_files`
  filegroup listing `:BUILD.bazel`, `:MODULE.bazel`, and one
  `//<pkg>:starlark_files` entry for every package above.

### Aspect
- New `tools/lint/no_comments.bzl`: `_no_comments_aspect_impl` uses
  `should_visit` / `filter_srcs` / `output_files` / `noop_lint_action`.
  For each `(src, output)` pair it creates one `run_shell` action that runs the
  `no_comments` binary with `arguments = [args]` and `"$@"`. It always writes
  `human.out` and `machine.out`; when `fail_on_violation` is false it also
  writes both exit-code files and exits 0, otherwise it exits the tool's code.
  Public factory: `lint_no_comments_aspect`.
- New `tools/lint/linters.bzl`: registers `no_comments` (binary
  `//tools/lint/starlark:no_comments`) and `no_comments_test`.
- New `tools/lint/BUILD.bazel`: `starlark_files()` plus the
  `no_comments_test(name = "no_comments", srcs = ["//:starlark_files"])` gate.

### Tool
- `tools/lint/starlark/no_comments.go`: `run(args []string, stdout, stderr
  io.Writer) int`; on the first retained comment prints
  `<path>:<line>:<col>: comments are not allowed` to stdout and returns 1.
  Exit codes stay 0/1/2. `firstComment` scans `file.Comments()` plus
  `syntax.Walk` (nil-guarded) and returns the earliest comment by line/column.
- `tools/lint/starlark/no_comments_test.go`: updated for the new signature and
  added exact stdout assertions (`<path>:<line>:<col>: ...`) for the
  whole-line, suffix, comment-only, nested, and EOF cases.
- `tools/lint/starlark/BUILD.bazel`: visibility narrowed to
  `//tools/lint:__pkg__`; kept `go_test`; added `starlark_files()`.

### Deletion
- Removed `tools/lint/starlark/lintall/main.go` and `BUILD.bazel`, then
  `rmdir tools/lint/starlark/lintall`. No `lintall`/`no_comments_all`
  references remain.

## Verification

All commands run from `/var/lib/opencode/dev/harness` with
`--noshow_progress --color=no --curses=no`.

| # | Command | Exit | Expected | Actual |
|---|---------|------|----------|--------|
| 1 | `bazel build //tools/lint/starlark:no_comments //tools/lint:no_comments` | 0 | pass | pass |
| 2 | `bazel test //tools/lint/starlark:no_comments_test --nocache_test_results` | 0 | pass | pass |
| 3 | `bazel test //tools/lint:no_comments --nocache_test_results --test_output=all` | 3 | fail (real comments) | fail (real comments) |
| 4 | `bazel build //...` | 0 | pass | pass |
| 5 | `bazel test //third_party/... //core/... //tools/... --nocache_test_results` | 3 | only `//tools/lint:no_comments` fails | 32/33 pass; only the gate fails |
| 6 | `bazel run //tools:verify` | 1 | only the new gate | `bazel test failed: exit status 3`; only the gate |
| 7 | `gofmt -l tools/lint/starlark/` | 0 | empty | empty |

Gate failure excerpt (step 3 / test log):

```
FAIL: //tools/lint:no_comments (Exit 1)
BUILD.bazel:1:1: comments are not allowed
```

The gate fails for the correct reason: real commented files. The aspect
produced 76 per-file outputs (75 source files plus `MODULE.bazel`) and the
generated test contains 76 `assert_exit_code` checks. Inspecting the per-file
exit codes shows **44 of 75** linted files currently contain comments. The
`lint_test` helper stops at the first failing assertion, so Bazel's log shows
only the first one (`BUILD.bazel:1:1`); additional examples present in the
outputs include `MODULE.bazel:15:1`, `core/BUILD.bazel:2:1`, and
`third_party/opencode/BUILD.bazel:33:1`.

## Files touched

- `MODULE.bazel`, `MODULE.bazel.lock`
- `BUILD.bazel`
- `_pkgtest/BUILD.bazel`, `core/BUILD.bazel`, `deploy/BUILD.bazel`,
  `platforms/BUILD.bazel`, `plugins/opencode/BUILD.bazel`,
  `plugins/opencode/magic-context/BUILD.bazel`, `toolchains/BUILD.bazel`,
  `tools/BUILD.bazel`, `tools/busybox_usage/BUILD.bazel`
- `third_party/BUILD.bazel` and all 24 `third_party/*/BUILD.bazel` packages
- `tools/lint/BUILD.bazel`, `tools/lint/starlark_files.bzl`,
  `tools/lint/no_comments.bzl`, `tools/lint/linters.bzl`
- `tools/lint/starlark/BUILD.bazel`, `tools/lint/starlark/no_comments.go`,
  `tools/lint/starlark/no_comments_test.go`
- Deleted: `tools/lint/starlark/lintall/main.go`,
  `tools/lint/starlark/lintall/BUILD.bazel`

Pre-existing unrelated working-tree changes were left untouched; nothing was
staged or committed.
