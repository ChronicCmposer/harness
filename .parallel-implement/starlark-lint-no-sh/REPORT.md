# Report: second Starlark linter `no_sh`

## Summary

Added a second AST-based Starlark linter, `no_sh`, alongside the existing
`no_comments` gate. It flags any call whose callee is the bare identifier
`sh_binary`/`sh_library` or a selector whose field is one of those names
(for example `native.sh_binary(...)`). Detection is AST-only, so the same words
in comments or string literals are ignored. The linter reuses the existing
generic `tools/lint/starlark/runner.go` and `tools/lint/starlark/lint.bzl`
without modifying either.

## Files created / modified

Created:

- `tools/lint/starlark/no_sh.go`
- `tools/lint/starlark/no_sh_test.go`

Modified:

- `tools/lint/starlark/BUILD.bazel` (added `go_binary no_sh` and `go_test no_sh_test`)
- `tools/lint/BUILD.bazel` (added a second `starlark_lint_test` instance `no_sh`)

No dependencies were added. Both new Go targets depend only on the existing
`//third_party/starlark-go:ast` and `//third_party/starlark-go:starlark-go`
targets already used by `no_comments`.

## Detection rules and message format

`no_sh.go` parses the file with the same `starlark.Parse` used by
`no_comments.go` and walks the AST. A violation is a `*syntax.CallExpr` whose
`Fn` is:

- a `*syntax.Ident` named `sh_binary` or `sh_library`, or
- a `*syntax.DotExpr` whose `Name.Name` is `sh_binary` or `sh_library`
  (covers `native.sh_binary`, `rules.sh_library`, etc.).

The earliest offending call by source position is reported. The position is
the callee name (`Ident.NamePos`, or `DotExpr.Name.NamePos`), falling back to
the call's `Lparen` if the name position is invalid. Comments and string
literals are not visited as calls, so they never match. `load(...)` arguments
that merely import the symbol are not calls, so they never match.

Message format:

```
<display>:<line>:<col>: <rule> is not allowed
```

Return codes match the legacy contract: 0 clean, 1 forbidden rule found,
2 read/parse/usage error. Verdict mode writes the message to the log and the
numeric code to the exit-code file, and always exits 0 after both writes;
it exits 2 only if an output cannot be written.

## Reuse of the shared runner and rule

`tools/lint/BUILD.bazel` instantiates the same `starlark_lint_test` rule a
second time with `tool = "//tools/lint/starlark:no_sh"`. `lint.bzl` emits one
`StarlarkLint` action per discovered file and a manifest; `runner.go` reads the
manifest and fails if any verdict is not `0`. Neither file was changed.

## Verification

| # | Command | Exit | Result |
|---|---------|------|--------|
| 1 | `bazel build //... --noshow_progress --color=no --curses=no` | 0 | 112 targets built |
| 2 | `bazel test //third_party/... //core/... //tools/... --noshow_progress --color=no --curses=no --nocache_test_results` | 0 | 36/36 tests pass |
| 3 | `bazel run //tools:verify --noshow_progress --color=no --curses=no` | 0 | build + full test pass |
| 4 | `gofmt -l tools/lint/starlark/` | 0 | empty output |
| 5 | action / manifest counts | 0 | 74 actions and 74 manifest lines per gate |
| 6 | negative probe | 3 | expected failure, then cleaned up |
| 7 | repo `sh_binary`/`sh_library` call scan | 0 | none found |

### Per-gate action / manifest counts

| Gate | StarlarkLint actions | Manifest lines | Non-zero verdicts |
|------|----------------------|----------------|-------------------|
| `//tools/lint:no_comments` | 74 | 74 | 0 |
| `//tools/lint:no_sh` | 74 | 74 | 0 |

The file set is unchanged from the previous 74-file discovery.

### Negative end-to-end test

Created `tools/lint/starlark/probe_sh.bzl` containing exactly
`sh_binary(name = "probe")\n`, then ran:

```
bazel test //tools/lint:no_sh --nocache_test_results --test_output=all \
  --noshow_progress --color=no --curses=no
```

Exit code: `3`. Output included:

```
FAIL: tools/lint/starlark/probe_sh.bzl
tools/lint/starlark/probe_sh.bzl:1:1: sh_binary is not allowed
```

The probe file was deleted. Remaining checks:

- `//tools/lint:no_sh` re-run: exit `0`.
- `//tools/lint:no_comments` re-run: exit `0`.
- Probe file absent; discovery back to 74 manifest lines.
- Repo-wide scan for `sh_binary(`/`sh_library(` calls found none.

## Repository state

No files were staged or committed. Unrelated uncommitted changes were left
untouched. No `#` comments were added to any `.bzl`, `BUILD.bazel`, or
`MODULE.bazel`.
