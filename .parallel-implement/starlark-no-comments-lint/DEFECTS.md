# Defect Log — Starlark "no comments" lint

Review of the subagent implementation of `PLAN.md` (`tools/lint/starlark/`).
Severity: **Critical** = unusable/wrong verdict; **High** = would crash or
materially mislead; **Medium** = accuracy/contract gap; **Low** = cosmetic,
redundant, or coverage nicety.

Independent review evidence (all exit 0):
`bazel build //tools/lint/starlark:no_comments`,
`bazel test //tools/lint/starlark:no_comments_test --nocache_test_results`,
`bazel build //...`, `bazel test //third_party/... //core/... //tools/...`,
`bazel run //tools:verify`; `gofmt -l` clean. Manual CLI: clean→0,
commented→1, missing file→2.

| ID | Severity | Category | Description | Evidence | Remediation / fix | Status |
|---|---|---|---|---|---|---|
| D-01 | High | Correctness (plan bug) | The plan's sample `syntax.Walk` callback calls `n.Comments()` unguarded. `Walk` calls `f(nil)` after every node, so the sample panics on the first node (nil interface deref) for every input. | `syntax/walk.go`: "Walk then calls f(nil)"; implementation uses `if n != nil && hasComments(n.Comments())`. | Nil guard added during implementation; all tests and manual runs pass. | Fixed |
| D-02 | Medium | Requirement interpretation | Usage/I/O/parse errors return **2**, but the original request said "exit 0 if no comment lines, exit 1 otherwise", which literally maps all non-clean outcomes to 1. Plan chose 2 to keep 1 meaning "comments found". | `no_comments.go` returns 2 for arg/read/parse failures; `TestRunArgs`, `TestRunUnreadable`, and the `invalid` case assert 2. | Confirm with owner. If literal 1-otherwise is required, map errors to 1 and update tests + plan. | Needs decision (documented in plan) |
| D-03 | Low | Verification | Subagent self-verification ran only the package build/test, omitting the plan's final policy checks (`bazel build //...`, `bazel run //tools:verify`). | Subagent report lists only package targets + manual CLI. | Reviewer ran all three: build/test/verify exit 0, 32/32 tests pass. | Fixed (verified in review) |
| D-04 | Low | Code quality | `hasComments(file.Comments())` pre-check is redundant: `syntax.Walk(file, …)` invokes the callback on the `*File` node first, so File (`After`) comments are already covered. | `no_comments.go` pre-check; `walk.go` starts with `f(n)` on the root. | Optional: drop the pre-check and rely on the walk, or keep for early exit. Behavior identical. | Open (optional) |
| D-05 | Low | Test coverage | Tests omit some edge shapes: comment-only with no trailing newline, suffix comment inside a nested expression (comprehension/lambda), and a string literal containing `#`. All behaved correctly in manual probes but are not regression-guarded. | Manual probes: comment-only no-NL→1, comprehension→1, lambda→1, `"# not a comment"`→0. | Add table cases for no-trailing-newline and one nested-expression suffix. | Open |

Counts: **Critical 0 · High 1 · Medium 1 · Low 3 · Total 5.** No critical
defects in the delivered binary; D-01 was a plan bug the implementation fixed,
D-02 is the only open contract question.
