# Defect log: second Starlark linter `no_sh`

| ID | Severity | Category | Description | Evidence | Remediation / fix | Status |
|----|----------|----------|-------------|----------|-------------------|--------|
| N1 | Low | Evasion | Name-based detection is evaded by aliasing or reassignment. `load(":defs.bzl", macro_alias = "sh_binary")` then calling `macro_alias(...)` is not flagged, nor is `f = sh_binary` followed by `f(...)`, because the callee identifier no longer ends in a forbidden name. | `no_sh_test.go` `load-only` case confirms `load(..., "sh_binary")` alone is ignored; only calls whose callee name is literally `sh_binary`/`sh_library` (or a selector field of that name) match. | Requires binding/resolution analysis or an import allowlist; out of scope for an AST name check. Accepted as a documented limitation. | Open / Accepted |
| N2 | Low | Coverage | Macro wrappers are only caught in the file where they call `native.sh_binary`/`sh_binary` directly. A macro `def my_binary(...): native.sh_binary(...)` is flagged in its defining `.bzl`, but a consumer that only calls `my_binary(...)` is not flagged, and a wrapper that calls another wrapper that eventually calls `sh_binary` is not traced. | `forbiddenCallee` inspects only the immediate callee of each call; it does not expand macros or follow cross-file call graphs. | This matches the task's AST-only, per-file contract. A transitive check would require symbol resolution across files. | Accepted |
| N3 | Low | Duplication | The same 74-file set is executed twice, once by `//tools/lint:no_comments` and once by `//tools/lint:no_sh`, doubling StarlarkLint actions and verdict artifacts. | `aquery` and manifests show 74 actions per gate; 148 total file actions. | Intentional: the generic `starlark_lint_test` rule is instantiated per tool. Sharing one action across tools would require a multi-tool rule change, which the task forbids. | Accepted |
| N4 | Low | Diagnostics (pre-existing) | As with `no_comments` (D11), read errors print the real exec path and parse errors print `<input>` rather than the display name, because `check` forwards the parse error verbatim. | `no_sh` mirrors `no_comments` `check`; verdict test `parse-error` only asserts the `no_sh: ` prefix. | Pass `display` into read/parse error formatting. Pre-existing pattern in the template; left unchanged to match the requested pattern. | Pre-existing (D11) |
| N5 | Medium | Fail-open (pre-existing) | As with `no_comments` (D12), an empty discovered file set would produce an empty manifest and the runner would pass trivially, silently disabling the gate. | `runner.go` iterates zero entries and returns 0; `lint.bzl` allows `srcs = []`. Discovery currently yields 74 files. | Fail when the manifest has zero entries and/or `fail()` in the rule on empty `srcs`. Pre-existing; out of scope here. | Pre-existing (D12) |
| N6 | Info | Syntax shape | The AST node for a field selector in this Starlark version is `*syntax.DotExpr` (with `Name *Ident`), not `SelectorExpr`. Detection uses `DotExpr.Name.NamePos`; the task's "Selector" wording maps to this node. | `syntax/syntax.go` defines `DotExpr` with `Name *Ident`; `native.sh_binary` test passes with column 8. | None; implemented against the actual API. | Resolved |
| N7 | Low | False positive | Selector matching is intentionally broad: any `<receiver>.sh_binary(...)` / `<receiver>.sh_library(...)` is flagged, even if the receiver is unrelated to Bazel's native rules (e.g. a struct field with that name). | `forbiddenCallee` accepts any `*syntax.DotExpr` whose `Name.Name` is `sh_binary`/`sh_library`, regardless of the receiver. | Conservative by design: banning the name is safer than allowing aliases. If a real false positive appears, restrict to a `native` receiver. | Accepted |

## Pre-existing findings referenced

The earlier `starlark-lint-go-runner` log's `D11` (diagnostics use exec path /
`<input>` instead of display) and `D12` (empty manifest fails open) remain open;
they are unchanged by this work.

## Final state

- Build, full test suite (36/36), and `//tools:verify` all pass (exit 0).
- `gofmt -l tools/lint/starlark/` is empty.
- Negative gate test exits 3 with the expected `FAIL:` line; probe cleaned up.
- Each gate has 74 actions / 74 manifest lines; all verdicts 0.
- No files staged or committed; unrelated changes preserved.
