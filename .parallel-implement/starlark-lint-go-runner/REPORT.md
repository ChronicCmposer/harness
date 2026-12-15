# C1: Remove all shell from the Starlark lint stack

## Summary

The Starlark lint gate no longer uses any shell. Both former shell sites are
replaced by Go binaries:

1. The per-file lint action now invokes `no_comments` directly through
   `ctx.actions.run`. `no_comments` gained an opt-in verdict-output mode that
   always exits 0 after writing a log and a numeric exit code.
2. The test executable is `lint_test_runner`, a stdlib-only Go binary that
   reads the generated manifest of verdicts and aggregates every failure.

`tools/lint/starlark_lint.bzl` contains no `run_shell`, no `#!/bin/bash`, and
no launcher text generation.

## Files created / modified / deleted

Created:

- `tools/lint/testrunner/main.go`
- `tools/lint/testrunner/main_test.go`
- `tools/lint/testrunner/BUILD.bazel`
- `.parallel-implement/starlark-lint-go-runner/REPORT.md`
- `.parallel-implement/starlark-lint-go-runner/DEFECTS.md`

Modified:

- `tools/lint/starlark/no_comments.go`
- `tools/lint/starlark/no_comments_test.go`
- `tools/lint/starlark_lint.bzl`
- `tools/lint/BUILD.bazel`

Deleted: none.

Nothing was staged or committed.

## CLI / verdict contract

`no_comments`:

```
no_comments <starlark-file>
no_comments [--name <display>] <starlark-file>
no_comments --log <path> --exit-code <path> [--name <display>] <starlark-file>
```

- Legacy mode keeps exit 0 (clean), 1 (comments), 2 (error) and prints the
  diagnostic to stdout/stderr as before.
- `--log` and `--exit-code` must be supplied together; otherwise usage error 2.
- Unknown `-` flags are usage errors (2). Exactly one positional file is
  required.
- Verdict mode writes the diagnostic (empty for clean files) to `--log`, writes
  `0`/`1`/`2` plus newline to `--exit-code`, and returns 0 after both writes.
- If either output write fails, `no_comments` prints to stderr and returns 2,
  failing the build action.
- Read/parse/comment logic is shared through `check(file, display) (int, string)`.
- Display format remains `<display>:line:col: comments are not allowed`.

`lint_test_runner`:

```
STARLARK_LINT_MANIFEST=<path> lint_test_runner
lint_test_runner [--manifest <path>] [--root <dir>]
```

- Root defaults to `$TEST_SRCDIR/$TEST_WORKSPACE`.
- Manifest lines: `<display>\t<verdict_short_path>\t<log_short_path>`; empty
  lines skipped.
- A verdict is a pass only when the trimmed content is exactly `0`. Missing,
  empty, or unreadable verdicts fail closed.
- On failure it prints `FAIL: <display>` and the readable log contents, keeps
  going through all entries, and returns 1 if any failed.
- Malformed manifest or usage errors return 2.

## How the two Go binaries replace both shell sites

- Old per-file `ctx.actions.run_shell` with `set +e` / `printf` is now
  `ctx.actions.run(executable = ctx.executable.tool, ...)`. The tool itself
  writes both outputs and exits 0, so Bazel needs no shell redirection or
  exit-code capture.
- Old generated `#!/bin/bash` test launcher is now a Go binary selected via
  `runner`. The rule returns the runner as the executable and emits
  `testing.TestEnvironment` with `STARLARK_LINT_MANIFEST`.

## Bazel 9 note on the executable

Bazel 9.3.3 rejects returning another rule's executable directly as
`DefaultInfo(executable = ctx.executable.runner)` ("should be created by the
same rule"). The rule therefore emits a symlink to the Go runner with
`ctx.actions.symlink(..., is_executable = True)` and returns that symlink as
the executable. It is a symlink to a Go binary, not a shell script.

## Verification

| # | Command | Exit |
|---|---------|------|
| 1 | `bazel build //... --noshow_progress --color=no --curses=no` | 0 |
| 2 | `bazel test //third_party/... //core/... //tools/... --noshow_progress --color=no --curses=no --nocache_test_results` | 0 |
| 3 | `bazel run //tools:verify --noshow_progress --color=no --curses=no` | 0 |
| 4 | `grep -n 'run_shell\|#!/bin/bash\|_launcher_content' tools/lint/starlark_lint.bzl` | 1 (no output) |
| 5 | `gofmt -l tools/lint/starlark/ tools/lint/testrunner/` | 0 (empty output) |
| 6 | `bazel test //tools/lint:no_comments --nocache_test_results --test_output=all ...` after adding temporary comments | 3 (both FAIL lines) |
| 7 | same gate after byte-identical restore (`cmp`) | 0 |

Negative test output:

```
FAIL: tools/lint/discover.bzl
tools/lint/discover.bzl:42:1: comments are not allowed
FAIL: tools/lint/starlark_lint.bzl
tools/lint/starlark_lint.bzl:62:1: comments are not allowed
```

Both files were restored byte-identically and verified with `cmp`.

## Action / manifest counts

- `bazel aquery 'mnemonic("StarlarkLint", //tools/lint:no_comments)'` reports
  **75** per-file actions.
- Generated manifest `bazel-bin/tools/lint/no_comments.manifest` has **75**
  tab-separated lines, and every referenced verdict/log exists.

The original count was 74. This change adds `tools/lint/testrunner/BUILD.bazel`,
which the discovery repo rule lints like every other `BUILD.bazel`, so the
expected count is now 75, not 74. No lint scope was skipped or excluded.

## Zero shell in `starlark_lint.bzl`

Confirmed: `grep -n 'run_shell\|#!/bin/bash\|_launcher_content'` produces no
matches. The rule uses only `ctx.actions.run`, `ctx.actions.write`, and
`ctx.actions.symlink`.

## Independent review probes

- Built binaries were run directly to probe failure modes:
  - empty manifest → `lint_test_runner` exits 0 (recorded as D12, fail-open).
  - `no_comments --name ORIGINAL/path.bzl` on a missing file → log uses the real
    exec path; on a parse error → log says `<input>` (recorded as D11).
- Full suite re-run independently: `bazel build //...` exit 0;
  `bazel test //third_party/... //core/... //tools/... --nocache_test_results`
  exit 0 (34/34); `bazel run //tools:verify` exit 0.
- Negative gate re-run independently: exit 3, printing both original paths;
  files restored byte-identically; gate re-run exit 0.
- `grep -n 'run_shell\|#!/bin/bash\|_launcher_content' tools/lint/starlark_lint.bzl`
  → no matches. Manifest = 75 lines; map == disk = 75.
