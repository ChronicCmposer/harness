# Community practice for linting Starlark/Bazel files when the linter is invoked by Bazel

Research window: material published or actively maintained 2024-2026, with older sources only where they are still the de facto standard. The local repo was inspected only for the applicability note; this report is external research.

## TL;DR

- **buildifier is the default Starlark formatter/linter.** It ships `-mode=check|diff|fix|print_if_changed` and `-lint=off|warn|fix`; in 2024-2026 the canonical CI invocation is still `buildifier -mode=check -lint=warn -warnings=...` over an enumerated file list. [1][2]
- **There are three accepted ways to make buildifier run "under Bazel":** (a) a `buildifier` executable rule run with `bazel run //:buildifier`; (b) a `buildifier_test` rule run with `bazel test //:check`; (c) a linter **aspect** (rules_lint's `lint_buildifier_aspect`) run via `bazel build --aspects=...` / `aspect lint`. [1][3][16]
- **`buildifier_test` is the modern gating model but has a known enumeration problem:** it needs an explicit `srcs` filegroup because it runs in the sandbox; the community workaround is `no_sandbox = True` plus `workspace = "//:WORKSPACE"`, which is explicitly documented in the rule and discussed at length in issue #1005. [3][10][11]
- **rules_lint is the de facto framework for polyglot, target-graph-aware linting under Bazel.** It models linting as Bazel aspects over targets, provides `lint_test`, changed-file/hold-the-line behaviour via the Aspect CLI, `--fix` patch output, and JSON/SARIF reports. It has been donated to `bazel-contrib` (the SIG approved the move on November 10; the 3.x rename was still in progress at time of writing), with ~100 contributors and ~30 language integrations. [12][13][15][21][35]
- **For Starlark specifically, rules_lint is a wrapper, not a replacement:** its `lint_buildifier_aspect` shells out to `buildifier --lint=warn` and normalises the output to SARIF. buildifier remains the actual rule engine. [16][24]
- **Hand-written lint binaries are idiomatic only for project-specific rules.** Teams package them as `go_binary` / `sh_binary` / `py_binary` and invoke with `bazel run`, or wrap them in a `lint_test`-style test or a custom aspect when per-target caching and changed-file scoping matter. Examples exist in 2026 repos. [15][17][30][31][32][33]
- **Exit codes are not fully standardised.** buildifier uses `0/1/2/3/4` (4 = check failed or lint warnings); most custom linters use `0` clean, `1` violations, `2` usage/IO. rules_lint and `lint_test` only require "0 vs non-zero"; they do not interpret 1 vs 2. [2][15]
- **Machine output is `--format=json` or `--format=sarif`, not `--output=json`.** Important caveat: when buildifier is given `--format`, it forces exit code 0, so CI must inspect the JSON `success` field rather than the process code. [1]

## Scope note: what "invoked by Bazel" means

There are four distinct integration points in the wild, and they behave differently:

| Integration point | Built by | Runs on | Typical use |
|---|---|---|---|
| `bazel run //:lint` | executable rule / `*_binary` | working tree, unsandboxed by default | developer auto-fix, full-tree checks |
| `bazel test //:lint` | `buildifier_test`, `lint_test`, `sh_test` | sandbox/test runner | CI gating, per-target assertions |
| `bazel build --aspects=...` | aspect + action | action graph / sandbox | hermetic per-target linting, remote cache |
| `bazel query` + shell | script outside Bazel | whatever the script does | changed-file CI selection |

The rest of the report uses these terms consistently.

## Findings by question

### 1. buildifier (`bazelbuild/buildtools`)

**Modes and flags (official).** buildifier's usage text states the mode selects `check`, `diff`, `fix`, or `print_if_changed`; the default mode is `fix`. `check` prints the names of files that need reformatting. The lint flag selects `off`, `warn`, or `fix`; the default lint mode is `off`. Therefore **buildifier with no flags does nothing useful for CI**: it rewrites files and exits 0. [2]

The documented lint invocations are:

```bash
buildifier --lint=warn path/to/file
buildifier --lint=fix path/to/file
```

`--warnings` accepts an explicit list, `all`, or `+`/`-` deltas against the default set, e.g. `--warnings=-positional-args,+unsorted-dict-items`. [1]

**File types.** `--type=build|bzl|workspace|module|default|repo|vendor` overrides auto-detection; `BUILD`, `BUILD.bazel`, `BUILD.oss`, `WORKSPACE`, `MODULE.bazel`, `*.bzl`, `*.sky` are recognised. `-r` walks a directory recursively. [1]

**Exit codes (official, from source).** The `usage()` function is explicit: [2]

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | syntax errors in input |
| 2 | usage errors (invoked incorrectly) |
| 3 | unexpected runtime errors / I/O / internal bugs |
| 4 | check mode failed (reformat needed) |

The implementation also sets exit code 4 whenever lint warnings are produced, in any mode (`if len(warnings) > 0 { exitCode = 4 }`). So `-lint=warn` is a failing gate, not merely advisory, once you are past the "print something" stage. [2]

**JSON and SARIF (official).** `--format=json` and `--format=sarif` work only with `--mode=check`. The JSON shape is `{success, files:[{filename, formatted, valid, warnings:[{start,end,category,actionable,autoFixable,message,url}], rewrites}]}`. Crucial caveat from the README: **when `--format` is provided, buildifier always returns 0 unless there is an internal failure or bad parameters**, so the `success` field must be checked. [1] This is frequently missed in CI scripts.

**How people wire it into Bazel.** The buildtools repo ships a Bazel rule. The README's canonical setup is: [1]

```starlark
load("@com_github_bazelbuild_buildtools//buildifier:def.bzl", "buildifier")

buildifier(
    name = "buildifier",
)
```

```bash
bazel run //:buildifier
```

But the actual rule factory reveals two important details: [3][4]

- The executable `buildifier` rule **adds the `manual` tag automatically**, so it is *not* picked up by `bazel test //...`. It is a developer/CI command, not a test gate.
- For the executable rule, `mode = "check"`, `"diff"`, and `"print_if_changed"` emit a deprecation notice telling you to migrate to `buildifier_test`. The `buildifier_test` rule defaults to `mode = "diff"`, accepts only `lint_mode` values `warn`/`fix`, and requires `srcs` — a list of labels for Starlark files — unless `no_sandbox` + `workspace` are used.

`buildifier_test` was introduced in PR #929 with an explicit filegroup recipe: [11]

```starlark
STARLARK_FILE_GLOB = [
    "**/*.bzl", "**/BUILD", "**/BUILD.bazel",
    "**/WORKSPACE", "**/WORKSPACE.bazel", "**/*.sky",
]

filegroup(name = "starlark_files", srcs = glob(STARLARK_FILE_GLOB))

buildifier_test(
    name = "check_starlark_format",
    size = "small",
    timeout = "short",
    srcs = ["//foo:starlark_files"],
    mode = "check",
)
```

**The enumeration problem is real and widely discussed.** Issue #1005 (opened 2021, still active in 2026) argues `buildifier_test` is not a suitable replacement for `mode=check` because `srcs` must be maintained by hand and `glob` does not cross package boundaries. The accepted workaround, posted in that issue, is: [10]

```starlark
buildifier_test(
    name = "example",
    size = "small",
    timeout = "short",
    lint_mode = "warn",
    mode = "diff",
    no_sandbox = True,
    workspace = "//:WORKSPACE",
)
```

The rule factory confirms this: `no_sandbox` requires `workspace`, and turns on `no-sandbox`, `no-cache`, and `external` tags. [3] That is the pragmatic "run over the whole repo from `bazel test`" escape hatch, at the cost of hermeticity and cacheability.

A real, maintained example of `buildifier_test` is in `rules_go`'s own test suite: it filters `WORKSPACE`/`BUILD`/`*.bzl` from `ctx.files.data`, writes a shell script that loops and calls `buildifier -mode=check -lint=warn -warnings="$warnings"`, and exits 1 if any file fails. This is a useful reference because it shows the explicit warning allowlist approach used by a large repo. [12]

**Version pinning.** The recommended modern install is `buildifier_prebuilt`, which fetches prebuilt platform binaries through Bazel toolchains instead of requiring `rules_go`: [8]

```starlark
load("@buildifier_prebuilt//:rules.bzl", "buildifier")

buildifier(
    name = "buildifier.check",
    exclude_patterns = ["./.git/*"],
    lint_mode = "warn",
    mode = "diff",
)
```

```bash
bazel run //:buildifier.check
```

You can also run the raw tools: `bazel run -- @buildifier_prebuilt//:buildozer ARGS` and `bazel run -- @buildifier_prebuilt//:buildifier ARGS`. The module supports pinning arbitrary buildtools versions with SHA-256 values. [8]

### 2. aspect-build / bazel-contrib `rules_lint`

**Current status.** `rules_lint` was donated to the `bazel-contrib` GitHub org; the announcement says the Bazel Rules Authors SIG approved the donation on November 10, the module is being republished as `rules_lint` 3.x (dropping the `aspect_` prefix), and it has ~100 contributors and ~30 language integrations. Existing `aspect_rules_lint` releases remain on the BCR. [21][35] This is strong evidence that it is the community-standard framework, not just one vendor's tool.

**The model.** Linters are Bazel **aspects**, not test rules or binaries. The user creates `tools/lint/linters.bzl`, declares linter aspects with factory functions, then registers them with the lint runner: [13]

```starlark
# tools/lint/linters.bzl (use @aspect_rules_lint on the 2.x release)
load("@rules_lint//lint:lint_test.bzl", "lint_test")
load("@rules_lint//lint:eslint.bzl", "lint_eslint_aspect")

eslint = lint_eslint_aspect(
    binary = Label("//tools/lint:eslint"),
    configs = [Label("//:eslintrc")],
)

eslint_test = lint_test(aspect = eslint)
```

The aspect factory takes `binary` (an executable target), config labels, and `rule_kinds` to decide which rule types it visits. For Starlark/buildifier the factory is `lint_buildifier_aspect(binary = Label("@buildifier_prebuilt//:buildifier"), warnings = "all")`. [16]

**Five usage modes documented by rules_lint:** [13]

1. Linter as code-review bot (Aspect Workflows; inline PR suggestions).
2. `bazel lint //path/to:targets` via the Aspect CLI — prints reports; exits 1 if a linter exits non-zero; offers to apply fixes.
3. A hand-written wrapper script for vanilla Bazel (the `lint.sh` gist), which runs `bazel build` with aspects and prints `AspectRulesLint` report files from the BES JSON.
4. **Fail the build:** add `--aspects=//tools/lint:linters.bzl%eslint` and `--@rules_lint//lint:fail_on_violation` (optionally `--keep_going`).
5. **Fail a test:** `lint_test(aspect = eslint)` in `linters.bzl`, then call `eslint_test(name = "lint", srcs = [":target"])` in BUILD files.

**`lint_test` mechanics (official source).** `lint_test(aspect)` returns a test rule whose `srcs` are `*_library`-style targets carrying the aspect. When the linter exits non-zero, the test prints the linter output and fails. It also writes JUnit XML with one testcase per linted target, so CI systems can display violations. There is an `expected_exit_code` attribute (default 0) for testing the linter itself. [15]

**Fix mode.** The flags are `--@rules_lint//lint:fix` (generate patch files) and, in the Aspect CLI, `aspect lint --fix`. There is no documented `NO_FIX` flag; the corresponding opt-outs are the `no-lint` target tag (skip a target) and the fact that fix patches are only applied when `--fix` is passed. [13][22] The `lint.sh` gist implements `--fix` and `--fix --dry-run` on top of `rules_lint_patch`. [19]

**Changed-file scoping.** With the Aspect CLI, `aspect lint` defaults to changed files and a `hold-the-line` strategy: pre-existing violations do not fail, only new ones. It diffs against the merge base and falls back to the GitHub PR Files API on shallow clones. `aspect format` formats only changed files by default; `--scope=all` widens it. [22][23] This is the current, first-class answer to "lint only what the PR touched." In vanilla Bazel, the aspect itself lints whatever targets you pass, so the wrapper/CI must compute the target set (see §4).

**Buildifier inside rules_lint.** This is the direct answer for a Starlark-only rule. `lint/buildifier.bzl` runs `buildifier --lint=warn --warnings=<...>` as an action, writes human and machine reports, converts the machine report to SARIF (buildifier has no SARIF mode), and supports patch mode by running `--lint=fix` then `--lint=warn`. By default it visits `bzl_library` targets; to lint `BUILD.bazel`, `MODULE.bazel`, or custom Starlark files you tag a filegroup with `starlark` or `lint-with-buildifier`: [16][24]

```starlark
filegroup(
    name = "starlark_files",
    srcs = ["BUILD.bazel", "MODULE.bazel", "defs.star"],
    tags = ["starlark"],
)
```

Then add `//tools/lint:linters.bzl%buildifier` to the `aspect lint` invocation. [24]

**Adding a new linter / custom binary.** rules_lint's own `lint/README.md` documents the contract for a new linter: an executable target (typically `*_binary`), a `my_linter_action` using `ctx.actions.run`/`run_shell`, an aspect implementation returning the `rules_lint_human`/`rules_lint_machine` output groups via `report_files`, and a factory function that captures labels/toolchains. Mnemonics must start with `AspectRulesLint` so the Aspect CLI can find reports. [17] This is the canonical way to register a custom tool without upstreaming it.

### 3. Custom lint binaries: do practitioners write their own?

**Yes, but for project-specific rules, not for general Starlark hygiene.** The common pattern is:

- **General formatting/lint:** adopt buildifier (and increasingly rules_lint's aspect wrapper). Nobody serious writes a general-purpose Starlark formatter.
- **Project-specific policy:** write a small binary. Examples:
  - A 2026 PR in `bpalermo/aether` adds a hermetic Bazel lint aspect for `gocognit`, explicitly reproducing rules_lint's output contract (`rules_lint_human` / `rules_lint_machine` / `_validation` output groups, `.out`/`.report` files, `.exit_code` sidecars) and registers it in `linters.bzl` plus `.bazelrc`. [30]
  - `elianiva/meiro` uses a pinned `golangci-lint` via `sh_binary(name = "lint", srcs = ["//tools:lint.sh"], args = ["$(rootpath @golangci_lint//:bin)"], data = [...])`, run with `bazel run //:lint`. [31]
  - `thundergolfer/bazel-linting-system` is an older but instructive custom aspect generator that selects a linter by rule kind and runs it with `ctx.actions.run`. [32]
  - Go teams use `nogo` for custom analyzers compiled into the build; a 2026 blog documents writing a custom analyzer and wiring it through `go_sdk.nogo(...)`. [33]
- **Whole-repo fix scripts:** `bazel run //:fix_lint` in `bazel-orfs` is a `py_binary` that resolves buildifier from runfiles and runs it on files changed since `origin/main`. [28]

**Packaging and hermeticity.** Custom binaries are normally declared as `go_binary`, `sh_binary`, or `py_binary` and passed to the aspect/test as an executable target. That gives Bazel runfiles, platform selection, and a pinned build. For per-file linting at scale, the aspect model is preferred because each target/file becomes an action with independent caching; a monolithic `bazel run` script re-lints everything. The `bpalermo` PR and `nogo` blog both call out per-package caching as the motivation. [30][33]

**What is *not* common:** a single-file, single-argument binary with no diagnostic output and no repo-wide test target. That looks like a unit-tested library utility rather than an integrated lint gate. (This is directly relevant to the local repo; see the applicability note.)

### 4. Exit-code and integration conventions

**Exit codes.** Two conventions coexist:

- **buildifier:** `0` success, `1` syntax, `2` usage, `3` runtime/IO, `4` check failed or lint warnings. [2]
- **Most standalone linters:** `0` clean, `1` violations found, `2` usage/IO/parse failure. This is the convention the local `no_comments` binary follows (`run` returns 0 clean, 1 comments, 2 error). [15][30]

rules_lint and `lint_test` do **not** distinguish 1 from 2: any non-zero means "violation" for `fail_on_violation`, and any non-zero makes `lint_test` fail. So the 1-vs-2 distinction matters for humans and for wrappers, but not for Bazel gating. [13][15]

**Diagnostics go to stderr.** buildifier reserves stdout for file contents and prints diagnostics to stderr unless `--format` is set; the README says `--format` output goes to stdout so it can be parsed. Custom linters should follow the usual `path:line:col: message` format on stderr; `lint_test` captures and prints linter output on failure. [1][2][15]

**`bazel test` vs `bazel run`.** The community split is:

- `bazel run` for **auto-fix** and developer convenience (`buildifier` rule, `format_multirun`, `bazel run //:lint -- --fix`). It runs in the working directory and can modify files.
- `bazel test` for **gating** (`buildifier_test`, `lint_test`, `sh_test`). It runs sandboxed and cannot modify the working tree.
- `bazel build --aspects=... --@rules_lint//lint:fail_on_violation` for **CI gating with remote cache**, optionally with `--keep_going`.

This is stated by rules_lint's docs and demonstrated by the `lint.sh` wrapper. [13][19] A DEV.to post from 2026 describes a team's correction from `bazel run //pkg:lint` to `bazel test` because their target was a `lint_test`; the author explicitly notes `bazel run` was "semantically off" and bypassed sandbox enforcement. [36]

**Enumerating target files.** Four patterns are common:

1. **`buildifier -r .`** — let the tool walk the tree. Simplest, but ignores Bazel package boundaries and generated files. [1]
2. **`filegroup` + `glob` + `buildifier_test srcs`** — explicit, sandbox-friendly, but must be maintained (issue #1005). [3][10][11]
3. **`bazel query` / git diff** — compute changed files or reverse deps in CI. Bazel's own `scripts/ci/ci.sh` does `bazel query "$file"` then `rdeps(//..., set(...))`; TensorFlow's CI pipes changed `BUILD` files to `buildifier -v -mode=diff`; Modular's `lint_helpers.py` diffs `origin/main` (or jj) and filters paths. [25][26][27]
4. **Aspects** — no enumeration at all: declare which rule kinds the aspect visits, and Bazel traverses the graph. This is the rules_lint model. [13][16]

**JSON output.** Use `--format=json` (buildifier), `--format=sarif`, or the linter's own machine format. The common mistake is `--output=json`, which is not a buildifier flag. Remember the `--format` → exit 0 caveat. [1]

### 5. Adjacent tools and practice

- **pre-commit hooks.** `pre-commit-buildifier` provides two hooks: `buildifier` (entry `buildifier-wrapper.sh fix -mode=fix -lint=fix`) and `buildifier-lint` (entry `buildifier-wrapper.sh lint -mode=diff -lint=warn`), with a file regex covering `*.bzl`, `*.sky`, `*.bazel`, `BUILD`, `WORKSPACE`, etc. [9] rules_lint's docs show the equivalent local hook: `entry: bazel run //:format`, `files: .*`, plus a warning that pre-commit is silent while Bazel fetches tools. [14]
- **`unused_deps`.** Part of buildtools; finds unused `java_library` deps and emits `buildozer` commands. Usage: `unused_deps TARGET...`, supports `:all` and `...`. This is the "fix-up" companion to buildifier, not a Starlark linter. [6]
- **`bazel-diff`.** Computes the exact impacted target set between two git revisions using Bazel query streamed protobuf; works on `.bzl`, `WORKSPACE`, `BUILD`, and regular files; designed for very large repos and avoids argument-list limits. This is the rigorous alternative to naive `git diff` + `bazel query`. [29]
- **Hermetic toolchain/version pinning.** Two accepted approaches:
  - `buildifier_prebuilt`: prebuilt release binaries selected by Bazel toolchains, pinned by `bazel_dep` plus SHA-256 values. Avoids `rules_go` as a dependency. [8]
  - `rules_lint` + `rules_multitool`: statically linked tools are pinned in `multitool.lock.json`; language-ecosystem tools are installed "in userland" so users control versions. [17]
  - The older approach — build buildifier from source via `http_archive` + `rules_go` — still works but is heavier and is what `buildifier_prebuilt` was created to avoid. [1][8]
- **Aspect CLI.** `aspect lint`, `aspect format`, `aspect buildifier` add the missing `bazel lint` command, changed-file scoping, hold-the-line, and PR comments. The migration guide explicitly separates formatting (`aspect buildifier`/`format`, auto-fix) from lint warnings (`aspect lint` + `lint_buildifier_aspect`, SARIF + PR comments). [20][22][23][24]

## Comparison table

| Approach | Accepted when | Invocation | Changed-file scoping | Auto-fix | Caching | Community status |
|---|---|---|---|---|---|---|
| **buildifier (stock binary)** | Any repo with Starlark; baseline hygiene | `buildifier -mode=check -lint=warn ...` | DIY: `git diff`, `bazel query`, `-r` | `-lint=fix` / `-mode=fix` | None (process-level) | De facto standard for Starlark [1][2] |
| **`buildifier` executable rule** | Developer convenience, full-tree runs | `bazel run //:buildifier` | DIY / tool walk | Yes | Bazel action cache for the binary | Common but `check`/`diff` modes deprecated in favor of test rule [3][4] |
| **`buildifier_test`** | CI gating in `bazel test //...` | `bazel test //:check_starlark_format` | Explicit `srcs` filegroup; `no_sandbox` workaround | No (sandboxed; use a `bazel run` target to rewrite) | Test cache; `no_sandbox` disables caching | Recommended modern buildifier-in-Bazel path, with enumeration caveat [3][10][11] |
| **rules_lint `lint_buildifier_aspect`** | Polyglot repo already using rules_lint; want SARIF/PR comments | `aspect lint` or `bazel build --aspects=...` | Aspect + `aspect lint` hold-the-line/changed files | `--fix` patches | Per-target actions, remote-cache friendly | Current community framework; buildifier wrapped as an aspect [13][16][21] |
| **rules_lint custom aspect** | Project-specific rule that must run per target | `bazel build --aspects=...` / `lint_test` | Aspect graph + Aspect CLI | If you implement patch output | Per-target actions | Increasingly common; documented recipe [15][17][30] |
| **Hand-written `go_binary` + `bazel run`** | One-off policy check, small team, no rules_lint dependency | `bazel run //tools/lint:foo -- file` | DIY | DIY | None unless wrapped | Legitimate for narrow rules; weakest integration [28][31] |
| **`sh_test` / `sh_binary` wrapper** | Simple gating without writing a rule | `bazel test //:lint` / `bazel run //:lint` | DIY or `-r` | DIY | Test cache | Common pragmatic pattern [31][36] |

## Integration recipes

### A. buildifier as a `bazel run` check (buildifier_prebuilt)

```starlark
# MODULE.bazel
bazel_dep(name = "buildifier_prebuilt", version = "8.5.1")
```

```starlark
# BUILD.bazel
load("@buildifier_prebuilt//:rules.bzl", "buildifier")

buildifier(
    name = "buildifier.check",
    exclude_patterns = ["./.git/*"],
    lint_mode = "warn",
    mode = "diff",
)
```

```bash
bazel run //:buildifier.check
```

Source: [8]. Note that `mode = "diff"` prints a diff; `mode = "check"` prints filenames and exits 4.

### B. buildifier as a `bazel test` gate

```starlark
# BUILD.bazel
load("@buildifier_prebuilt//:rules.bzl", "buildifier_test")

filegroup(
    name = "starlark_files",
    srcs = glob([
        "**/*.bzl", "**/BUILD", "**/BUILD.bazel",
        "**/WORKSPACE", "**/WORKSPACE.bazel", "**/*.sky",
    ]),
)

buildifier_test(
    name = "check_starlark",
    size = "small",
    srcs = [":starlark_files"],
    lint_mode = "warn",
    mode = "check",
)
```

```bash
bazel test //:check_starlark
```

Sources: [3][11]. Two caveats: `glob` is package-scoped, so a root-level filegroup will not see other packages (the original PR defines `//foo:starlark_files` in each package); and if the `srcs` maintenance burden is unacceptable, both buildtools' and buildifier_prebuilt's `buildifier_test` support `no_sandbox = True` with `workspace = "//:WORKSPACE"`. [3][8][10][11]

### C. rules_lint buildifier aspect

```starlark
# MODULE.bazel — current BCR release (the @rules_lint 3.x rename was still in flight at time of writing)
bazel_dep(name = "aspect_rules_lint", version = "2.9.1")
bazel_dep(name = "buildifier_prebuilt", version = "8.5.1")
```

```starlark
# tools/lint/linters.bzl
# On main / rules_lint 3.x the module label is @rules_lint; on 2.x it is @aspect_rules_lint.
load("@aspect_rules_lint//lint:buildifier.bzl", "lint_buildifier_aspect")

buildifier = lint_buildifier_aspect(
    binary = Label("@buildifier_prebuilt//:buildifier"),
    warnings = "all",
)
```

```starlark
# tools/lint/BUILD.bazel
filegroup(
    name = "starlark_files",
    srcs = ["BUILD.bazel", "MODULE.bazel"],
    tags = ["starlark"],
)
```

```bash
# vanilla Bazel: produce reports
bazel build --aspects=//tools/lint:linters.bzl%buildifier \
  --output_groups=rules_lint_human //...
# fail on violations (use --@rules_lint//... on the 3.x module)
bazel build --aspects=//tools/lint:linters.bzl%buildifier \
  --@aspect_rules_lint//lint:fail_on_violation //...
# apply fixes (Aspect CLI)
aspect lint --fix //...
```

Sources: [13][16][22][24].

### D. rules_lint `lint_test` for a custom binary

```starlark
# tools/lint/linters.bzl (use @aspect_rules_lint on the 2.x release)
load("@rules_lint//lint:lint_test.bzl", "lint_test")

my_lint = lint_my_lint_aspect(   # your factory returning an aspect
    binary = Label("//tools/lint:my_lint"),
)

my_lint_test = lint_test(aspect = my_lint)
```

```starlark
# some package BUILD.bazel
load("//tools/lint:linters.bzl", "my_lint_test")

my_lint_test(
    name = "lint",
    srcs = [":my_library"],
)
```

```bash
bazel test //path:lint
```

Source: [15]. The aspect must return `rules_lint_human`/`rules_lint_machine` output groups; see [17] for the full contract.

### E. Vanilla changed-file CI loop

```bash
base=$(git merge-base origin/main HEAD)
files=$(git diff --name-only --diff-filter=d "$base" -- '*.bzl' 'BUILD' 'BUILD.bazel' 'WORKSPACE' 'MODULE.bazel')
buildifier -mode=check -lint=warn -warnings=all $files
```

This is the pattern used by TensorFlow and Modular's helpers. [26][27] For target-level selection, use `bazel query "rdeps(//..., set($files))"` as in Bazel's own CI script, or use `bazel-diff` for large repos. [25][29]

## Applicability note for this repo

Current state (inspected locally): `tools/lint/starlark/no_comments.go` is a `go_binary` with a `go_test` unit test. `run` returns `0` clean, `1` comments found, `2` argument/read/parse error; it accepts exactly one file; it prints usage/errors to stderr but **prints nothing when comments are found**; it has no `--format` machine output and no multi-file/recursive mode. `BUILD.bazel` declares `go_binary` and `go_test` only. `MODULE.bazel` has `rules_go 0.65.0` but no `buildifier_prebuilt` or `rules_lint`.

**Is this idiomatic?** Partly. Writing a small Go binary for a project-specific rule is a legitimate pattern, and `go_binary` + unit test is the right packaging. But as an *integrated lint gate* it is incomplete relative to community practice:

- No `bazel test` target actually runs the linter over the repo's Starlark files. The existing `go_test` only tests `run()` on temp files. There is no analogue of `buildifier_test`/`lint_test` gating `bazel test //...`.
- The binary is single-file. buildifier, rules_lint actions, and custom linters in the wild accept a file list or operate per target.
- Violations are silent. Community linters print `path:line:col: message` (or JSON/SARIF) because humans and CI need the location; `lint_test` prints linter output on failure. [1][15]
- 1-vs-2 exit codes are reasonable, but the repo's own defect log (`.parallel-implement/starlark-no-comments-lint/DEFECTS.md`) notes the original requirement said "1 otherwise", so this should be settled and documented. Either is acceptable to rules_lint, which only checks non-zero. [15]
- No suppression mechanism (buildifier uses `# buildifier: disable=<category>`; custom linters need an equivalent), so a legitimate comment cannot be exempted.

**What the community would do instead / in addition:**

1. **Baseline buildifier** even if the custom rule stays: add `buildifier_prebuilt` and a `buildifier_test` (or `buildifier` run target) with `-mode=check -lint=warn`. This covers formatting and the standard warning set, which the custom rule does not. [1][8]
2. **Wrap the custom binary in a real test.** The lowest-effort fix is an `sh_test`/`buildifier_test`-style rule that takes a `filegroup` of Starlark files and loops over them, or a rules_lint `lint_test` with a small custom aspect. The latter gives per-target actions, changed-file scoping via `aspect lint`, and report output groups. [15][17]
3. **Improve the CLI contract:** accept multiple files (`no_comments file1 file2 ...`), optionally `-r`/`-` stdin; print `file:line:col: comment not allowed` to stderr on violation; keep `0/1/2` but document them; consider `--format=json` for machine consumption. This matches buildifier's stderr/diagnostic convention without copying its 4-code scheme. [1][2]
4. **Register it with rules_lint if the repo adopts rules_lint:** create `tools/lint/linters.bzl` with a `lint_no_comments_aspect`, return `rules_lint_human`/`rules_lint_machine`, add `no_comments_test = lint_test(aspect = ...)`, and tag Starlark filegroups `starlark`/`lint-with-no-comments`. This is exactly the "adding a new linter" recipe. [15][17]
5. **Add a suppression convention** (e.g. `# no-comments: disable` on a line) and test it, mirroring buildifier's `# buildifier: disable=<category>`. [1]
6. **Pin versions** via `bazel_dep` (`aspect_rules_lint` 2.x today / `rules_lint` 3.x after the rename, `buildifier_prebuilt` 8.5.x) rather than fetching release binaries manually; the repo already uses Bzlmod and a pinned Go SDK, so this fits. [8][21][35]

Given the repo's hermetic, Bzlmod-based setup, the most idiomatic minimal change is: keep the Go binary, but add an integration test target that runs it over a `filegroup` of Starlark files, make it print locations, and add buildifier as the general-purpose baseline. If the repo expects more Starlark-specific policy rules later, adopting rules_lint and expressing `no_comments` as an aspect is the scalable path.

## Evidence quality

**Official docs/source (strong):**
- buildifier README, `buildifier.go`, `factory.bzl`, `buildifier.bzl`, `def.bzl`: modes, flags, exit codes, JSON/SARIF, test rule attrs. [1][2][3][4][5]
- `unused_deps` README, buildtools README, buildifier_prebuilt README. [6][7][8]
- rules_lint `docs/linting.md`, `docs/formatting.md`, `lint_test.bzl`, `buildifier.bzl`, `lint/README.md`, example `linters.bzl`. [13][14][15][16][17][18]
- Aspect CLI task docs and migration guide (first-party but vendor docs). [22][23][24]
- bazel-diff README. [29]
- Bazel's own CI script, TensorFlow CI, Modular lint helper, OpenROAD fix script: primary code, though not normative docs. [25][26][27][28]

**Vendor blog / narrative (medium):**
- Aspect's "Announcing Linting for Bazel" explains the design philosophy (linters as code review comments, not tests) and the format/lint split. Useful for intent, not for adoption metrics. [20]
- Aspect's donation announcement gives contributor/language counts and governance; it is a vendor announcement but corroborated by the `bazel-contrib/rules_lint` repo and BCR module. [21][35]

**Community/anecdote (weaker, but concrete):**
- The 2026 DEV.to post on switching `bazel run` to `bazel test` for `lint_test` is one team's experience; it matches the documented semantics. [36]
- `bpalermo/aether` PR #555, `meiro` BUILD, `bazel-linting-system`, and the 2026 `nogo` blog are individual repos/blogs showing real patterns; they are existence proofs, not surveys. [30][31][32][33]
- Issue #1005 is a long-running community complaint with a concrete workaround; treat the workaround as widely known, not necessarily universal. [10]

**Conflicting or ambiguous advice:**
- buildifier's README still documents the executable `buildifier` rule, while its own factory deprecates `check`/`diff` on that rule and points to `buildifier_test`; meanwhile `buildifier_test` requires manual `srcs`. The community has not fully converged, hence the `no_sandbox` workaround. [1][3][10]
- rules_lint's philosophy says lint should be review comments rather than tests, yet it ships `lint_test` and documents `bazel test` gating. Both are supported; the "right" choice depends on whether you want hard gating or review-time suggestions. [13][20]
- Exit codes: buildifier's 4 vs the common 1. There is no single standard; rules_lint deliberately only checks non-zero. [2][15]
- "Is rules_lint the default?" It is the dominant *framework* for polyglot Bazel linting and is now community-governed, but for Starlark-only repos buildifier alone remains extremely common. Evidence of universal adoption is thin; the claim should be "de facto framework," not "everyone uses it." [21][35]
- The question mentions `NO_FIX`; no such flag was found in rules_lint docs or source. The real controls are `--@rules_lint//lint:fix`, `--fix`, and the `no-lint` tag. [13][22]

## Sources

1. https://github.com/bazelbuild/buildtools/blob/main/buildifier/README.md — official buildifier README: modes, lint modes, `--warnings`, Bazel rule, JSON/SARIF shapes, `--format` exit-0 caveat.
2. https://github.com/bazelbuild/buildtools/blob/main/buildifier/buildifier.go — official source: CLI usage, default `fix`/`off`, exit codes 0-4, lint warnings set exit 4.
3. https://github.com/bazelbuild/buildtools/blob/main/buildifier/internal/factory.bzl — official rule factory: attrs, `buildifier_test` defaults, `srcs`/`no_sandbox`/`workspace`, deprecation of `check`/`diff` on executable rule.
4. https://github.com/bazelbuild/buildtools/blob/main/buildifier/buildifier.bzl — official rule definitions and automatic `manual` tag.
5. https://github.com/bazelbuild/buildtools/blob/main/buildifier/def.bzl — official public exports.
6. https://github.com/bazelbuild/buildtools/blob/main/unused_deps/README.md — official `unused_deps` usage.
7. https://github.com/bazelbuild/buildtools/blob/main/README.md — official tool index.
8. https://github.com/keith/buildifier-prebuilt/blob/main/README.md — official buildifier_prebuilt docs: `buildifier` rule, `bazel run`, version/SHA pinning.
9. https://github.com/keith/pre-commit-buildifier/blob/master/.pre-commit-hooks.yaml — official pre-commit hook definitions.
10. https://github.com/bazelbuild/buildtools/issues/1005 — community issue on `buildifier_test` vs `mode=check`; `no_sandbox` workaround example.
11. https://github.com/bazelbuild/buildtools/pull/929 — introduction of `buildifier_test` with filegroup example.
12. https://github.com/bazelbuild/rules_go/blob/master/tests/buildifier_test.bzl — real `buildifier_test` wrapper in rules_go, with explicit warning allowlist.
13. https://github.com/aspect-build/rules_lint/blob/main/docs/linting.md — official rules_lint linting docs: aspects, five usage modes, `lint_test`, `fail_on_violation`, `no-lint`.
14. https://github.com/aspect-build/rules_lint/blob/main/docs/formatting.md — official formatting docs: `format_multirun`, `bazel run //:format`, pre-commit.
15. https://github.com/aspect-build/rules_lint/blob/main/lint/lint_test.bzl — official `lint_test` implementation/docs: `srcs` aspects, non-zero fails, JUnit XML.
16. https://github.com/aspect-build/rules_lint/blob/main/lint/buildifier.bzl — official buildifier aspect: action, reports, SARIF conversion, tags.
17. https://github.com/aspect-build/rules_lint/blob/main/lint/README.md — official "adding a new linter" contract (`*_binary`, action, aspect, output groups).
18. https://github.com/aspect-build/rules_lint/blob/main/examples/rust/tools/lint/linters.bzl — real aspect factory + `lint_test` example.
19. https://gist.github.com/alexeagle/44fd5444b43707766f59a3be2422dc63 — vanilla `lint.sh` wrapper: aspects, `--fail-on-violation`, `--fix`, report extraction.
20. https://aspect.build/blog/lint — Aspect's design narrative: format vs lint, code-review comments, rules_lint layers.
21. https://aspect.build/blog/aspect-rulesets-are-moving-to-bazel-contrib — donation to bazel-contrib, ~100 contributors, ~30 languages, 3.0 rename.
22. https://aspect.build/docs/cli/tasks/lint — `aspect lint` options: `--fix`, hold-the-line, changed files, fix flag label.
23. https://aspect.build/docs/cli/tasks-ci — changed-file detection, hold-the-line, CI task table.
24. https://aspect.build/docs/cli/migration/buildifier — buildifier in Aspect CLI, `lint_buildifier_aspect`, `starlark` tags, SARIF.
25. https://github.com/bazelbuild/bazel/blob/master/scripts/ci/ci.sh — changed-file → `bazel query`/`rdeps` CI selection.
26. https://github.com/tensorflow/tensorflow/blob/master/ci/official/utilities/code_check_changed_files.bats — buildifier on changed BUILD files.
27. https://github.com/modular/modular/blob/2b9eb0f7/bazel/lint/lint_helpers.py — changed-file detection with git/jj and path filtering.
28. https://github.com/The-OpenROAD-Project/bazel-orfs/blob/main/fix_lint.py — `bazel run //:fix_lint`, buildifier from runfiles, changed files.
29. https://github.com/Tinder/bazel-diff/blob/master/README.md — impacted-target computation between revisions.
30. https://github.com/bpalermo/aether/pull/555 — 2026 custom hermetic lint aspect reproducing rules_lint output contract.
31. https://github.com/elianiva/meiro/blob/master/BUILD.bazel — `sh_binary` lint target with pinned golangci-lint, `bazel run //:lint`.
32. https://github.com/thundergolfer/bazel-linting-system/blob/master/generator.bzl — custom lint aspect generator selecting linters by rule kind.
33. https://nerden.de/nogo_bazel/ — 2026 blog on `nogo` and writing a custom Go analyzer.
34. https://aspect.build/docs/bazel/javascript/aspect_rules_lint/lint_eslint — official `lint_eslint_aspect` usage and `*_binary` pattern. (Supporting example of factory/binary convention.)
35. https://github.com/bazel-contrib/rules_lint — new community home and README/module rename notice.
36. https://dev.to/mbarzeev/mastering-your-frontend-build-with-bazel-linting-3a1a — 2026 practitioner post on using `lint_test` and invoking it with `bazel test`, not `bazel run`.
