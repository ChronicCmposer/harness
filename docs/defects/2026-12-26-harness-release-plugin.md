# Defect Log — Harness project-local release plugin (2026-12-26)

Scope reviewed: `.opencode/plugins/harness-release/` (`index.ts`, `config.ts`,
`commit.ts`, `runner.ts`, `state.ts`, `outcome.ts`, Bun tests, Go `plugin_test`
runner), `tools/bump_version/` wrapper, `third_party/workspace-tools/`
materialization, and comparison against `/root/dev/strimserver/.opencode/plugins/strimserver-release/`.
The plugin is intentionally project-local only and is not referenced by
`plugins/`, deployment archives, `plugins/index.json`, `deploy/README.md`, or
the OpenCode image/mount tests.

| ID | Severity | Category | Status | Evidence | Description | Resolution / next step |
|----|----------|----------|--------|----------|-------------|-------------------------|
| H-REL-0 | Medium | layout / release scope | fixed | `rg --hidden` finds no `plugins/opencode/harness-release`, `harness_release_plugin_archive`, or `plugins/harness-release.tar` references; plugin files exist only under `.opencode/plugins/harness-release/`. | An initial implementation placed the plugin under `plugins/opencode/harness-release/` and wired it into the deployment archive, plugin index, mount test inputs, and READMEs, violating the accepted project-local-only constraint (it would have shipped in the image). | Reverted all `plugins/`, `core/`, `deploy/`, and config-migration edits and recreated the plugin only at `.opencode/plugins/harness-release/`; added README/AGENTS notes stating it is not packaged. |
| H-REL-1 | High | wrapper / release blocker | fixed | Before fix: `bazel run //:bump_version -- --help` exited 1 with `bump_version: cannot locate pinned workspace-tools bump_version runfile`. After fix: `bazel run --workspace_status_command=/bin/true //:bump_version -- --help` prints `usage: ... [--branch <name>] [--message-prefix <text>] [major|minor|patch]` and exits 0. | Bazel 9 `bazel run` executes the Go wrapper with cwd inside `<exe>.runfiles/_main` and without `RUNFILES_DIR`/`RUNFILES_MANIFEST_FILE`; the wrapper only searched those env vars and ancestor directories, not sibling `<exe>.runfiles` or cwd. This also breaks `harness_bump_patch`, which runs `bazel run //:bump_version -- patch`. | Added `<exe>.runfiles` and cwd runfiles-root lookup in `tools/bump_version/main.go`; added `TestResolveBinaryFromExecutableRunfiles` and `TestResolveBinaryFromRunfilesCwd`. Updated the earlier H-BUMP-2 note whose root cause was this wrapper defect, not only the bootstrap quirk. |
| H-REL-2 | Low | test harness | fixed | Before fix: `bazel test ... --test_arg=-test.v` failed with `cannot resolve test input "-test.v"`. After fix: `bazel test --workspace_status_command=/bin/true //.opencode/plugins/harness-release:plugin_test //tools/bump_version:bump_version_test --nocache_test_results --test_output=all` passes 2/2. | The Go test runner called `flag.Parse()` after Bazel had appended positional test args first, so test flags after positional args were treated as plugin source paths. | Filtered flag-style arguments in `positionalArgs()`; test inputs are filesystem paths and do not begin with `-`. |
| H-REL-3 | Medium | hermetic test dependency | fixed | Before fix: direct local run of `plugin_test` failed in `commit.test.ts` with `git-receive-pack: command not found` (host `/bin/git` has no `git-receive-pack`); Bazel remote execution passed only because the remote worker's host git had it. After fix: local strategy `bazel test --strategy=TestRunner=local --spawn_strategy=local ...` passes; direct verbose runner shows 4+5+6+4+1 Bun tests and bundle pass (20 Bun tests). | Plugin commit tests depended on an ambient host `git` from `PATH`, violating the repository rule that tests use hermetic Bazel-provided tools only and making local runs fail. | `plugin_test` now depends on pinned `//third_party/git:git` and creates a temporary bin directory with `git`, `git-receive-pack`, and `git-upload-pack` symlinks prepended to `PATH` for the Bun tests. |
| H-REL-4 | Info | comparison against strimserver | verified | `diff -u` against `/root/dev/strimserver/.opencode/plugins/strimserver-release/` shows identical `commit.ts`, `runner.ts`, and `outcome.ts`; `state.ts` differs only in the `harness-release` state namespace; `index.ts` keeps the same durable Tool.durable/wait/cancel architecture and maps the four tools to Harness's `//:bump_version`, `//:publish` build/publish plan. | Needed to confirm the adaptation preserved Strimserver's durable job/state/log behavior and generic current-branch commit semantics. | Added a Harness test proving `planCommit` forwards the checked-out non-`main` branch as `HEAD:<branch>`; kept only `harness_bump_patch` exposed for the Harness wrapper's `main` policy. |

## Verification evidence

- `bazel test --workspace_status_command=/bin/true //.opencode/plugins/harness-release:plugin_test //tools/bump_version:bump_version_test --nocache_test_results --test_output=all`
  — `Executed 2 out of 2 tests: 2 tests pass`.
- Local hermetic run of the built `plugin_test` binary with pinned Git and Bun:
  `config.test.ts` 4 pass, `state.test.ts` 5 pass, `runner.test.ts` 6 pass,
  `commit.test.ts` 4 pass, `outcome.test.ts` 1 pass, plus `TestPluginBundle`
  PASS (`PASS` overall).
- `bazel run --workspace_status_command=/bin/true //:bump_version -- --help`
  — prints the shared binary usage line and exits 0.
- `rg --hidden` verification — no plugin references under `plugins/`,
  deployment archives/index, or `/config/opencode/plugins`.
- `git diff --check` — exit 0 for all changed plugin/wrapper/docs/Bazel files.

No Critical defects remain; H-REL-0, H-REL-1, H-REL-2, and H-REL-3 are fixed and
covered by the checks above.
