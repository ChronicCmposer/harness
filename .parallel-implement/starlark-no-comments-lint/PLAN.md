# Plan: Starlark "no comments" lint binary

## Contract
Implement `tools/lint/starlark/no_comments.go` (`package main`): lint one Starlark file for `#` comments.
- Exactly one positional arg (`len(os.Args[1:]) == 1`).
- Exit **0** = no retained comments; **1** = >=1 retained comment; **2** = usage/I/O/parse error (stderr). 1 is the verdict only; errors never map to 1.
- "Comment" = any comment retained by `syntax.RetainComments` (`Before`, `Suffix`, `After`), including nested and comment-only files.

## Parser facts (verified)
- `//third_party/starlark-go:ast` (`harness/third_party/starlark-go`, pkg `starlark`): `Parse(src string) (*syntax.File, error)`, RetainComments, nil+err on invalid (ref `third_party/starlark-go/parse.go`).
- Also depend on `//third_party/starlark-go:starlark-go` (alias `@starlark_go//syntax`) for direct `syntax` imports; rules_go does not re-export deps.
- `Node.Comments() *syntax.Comments` has `Before/Suffix/After []Comment`; `Comment.Text` includes `#`; may be nil.
- EOF/comment-only leftovers attach to `*syntax.File` (embeds `commentsRef`) -> check `file.Comments()`.
- `syntax.Walk(n, f)` walks the full tree; comments can attach to nested nodes.

## Code (`tools/lint/starlark/no_comments.go`)
Behavior is fully expressed below: arg-count/read/parse failures -> 2; check `file.Comments()` then `syntax.Walk` for the first commented node -> 1; else 0.
```go
package main

import (
	"fmt"
	"io"
	"os"

	"go.starlark.net/syntax"

	starlark "harness/third_party/starlark-go"
)

const usage = "usage: no_comments <starlark-file>\n"

func main() { os.Exit(run(os.Args[1:], os.Stderr)) }

// run returns 0 clean, 1 comments found, 2 error.
func run(args []string, stderr io.Writer) int {
	if len(args) != 1 {
		fmt.Fprint(stderr, usage)
		return 2
	}
	src, err := os.ReadFile(args[0])
	if err != nil {
		fmt.Fprintf(stderr, "no_comments: read %s: %v\n", args[0], err)
		return 2
	}
	file, err := starlark.Parse(string(src))
	if err != nil {
		fmt.Fprintf(stderr, "no_comments: %v\n", err)
		return 2
	}
	if hasComments(file.Comments()) {
		return 1
	}
	found := false
	syntax.Walk(file, func(n syntax.Node) bool {
		if hasComments(n.Comments()) {
			found = true
			return false
		}
		return true
	})
	if found {
		return 1
	}
	return 0
}

func hasComments(c *syntax.Comments) bool {
	return c != nil && (len(c.Before) > 0 || len(c.Suffix) > 0 || len(c.After) > 0)
}
```

## Bazel (`tools/lint/starlark/BUILD.bazel`, new)
```python
load("@rules_go//go:def.bzl", "go_binary", "go_test")

go_binary(
    name = "no_comments",
    srcs = ["no_comments.go"],
    deps = [
        "//third_party/starlark-go:ast",
        "//third_party/starlark-go:starlark-go",
    ],
)

go_test(
    name = "no_comments_test",
    size = "small",
    srcs = ["no_comments.go", "no_comments_test.go"],
    deps = [
        "//third_party/starlark-go:ast",
        "//third_party/starlark-go:starlark-go",
    ],
)
```
Targets stay package-private (omit `package(default_visibility=...)`); CLI targets need no visibility. `go_test` compiles impl + test so `run` is callable. No MODULE/WORKSPACE edits; `//tools/...` auto-discovers.

## Tests (`no_comments_test.go`, package main)
`t.TempDir()` + `os.WriteFile`; call `run([]string{path}, &buf)` in-process; assert int and (errors) non-empty stderr. Cases: clean `"x = 1\n"`->0; whole-line `"# hi\nx = 1\n"`->1; suffix `"x = 1 # t\n"`->1; comment-only `"# c\n"`->1; nested `"def f():\n # i\n return 1\n"`->1; EOF `"x = 1\n# eof\n"`->1; invalid `"x =\n"`->2; zero args->2 (usage); extra args->2; unreadable path->2.

## Verify (repo root)
```sh
bazel build //tools/lint/starlark:no_comments --noshow_progress --color=no --curses=no
bazel test //tools/lint/starlark:no_comments_test --nocache_test_results --noshow_progress --color=no --curses=no
bazel build //... --noshow_progress --color=no --curses=no
bazel run //tools:verify --noshow_progress --color=no --curses=no
```
Expect: build ok; tests pass; `//...` clean; `//tools:verify` exit 0.

## Guardrails
- Only add `tools/lint/starlark/`; leave unrelated working-tree changes.
- No WORKSPACE (bzlmod). Load symbols explicitly. Depend on the alias, not `@starlark_go//syntax`.
- On the first Bazel error, read and diagnose before retrying. Do not stage/commit. Keep output small.

Refs: `third_party/starlark-go/{parse.go,BUILD.bazel,parse_test.go}`, `tools/BUILD.bazel`, `tools/busybox_usage/BUILD.bazel`, `tools/verify.go`, `AGENTS.md`.
