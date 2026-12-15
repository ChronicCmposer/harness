# Phase 2 Report — Strict Local Preflight Validation and Tests

## Files changed / created

Created:
- `third_party/git/provenance/provenance_test.c`
- `.parallel-implement/provenance-adapter/PHASE2_REPORT.md`

Modified:
- `third_party/git/provenance/provenance.c` — implemented strict local preflight checks, getter lifecycle/cache, error aggregation, and repository path normalization.
- `third_party/git/provenance/provenance.h` — updated documentation for Phase 2 behavior; exact five signatures unchanged.
- `third_party/git/BUILD.bazel` — added `cc_test(name = "provenance_test", ...)`; preserved `provenance_sources` filegroup and public alias.
- `.parallel-implement/provenance-adapter/DEFECTS.md` — appended Phase 2 findings (P2-D1..P2-D7), preserving Phase 1 rows.

Unchanged by Phase 2:
- `third_party/git/git-module-extension.bzl` (still installs only `provenance.c`/`provenance.h`; test file is not copied into `@git`).
- `tools/workspace_status/*`, `.bazelrc`, `MODULE.bazel`, Phase 1 report.
- Pre-existing unrelated working-tree changes.

## Implementation summary

### Preflight checks (`harness_git_preflight`)
- Validates `error`/`error_size` and initialized adapter; otherwise returns `-1` with a descriptive error.
- Clears the error buffer and uses an error accumulator to append all failed checks newline-separated, with safe truncation and guaranteed NUL termination on small buffers.
- On any failure: returns `-1`, resets/clears the validated cache and preflight flag so getters remain unusable.
- On success: caches the 40-char lowercase HEAD hex and tag name, sets `preflight_validated`, returns `0`.
- Comment documents that Phase 2 validates local state only and remote checks are added in Phase 3.

Local checks:
1. **Branch**: uses `refs_read_symbolic_ref` on `HEAD`. Detached (`NOT_A_SYMREF`) reports `HEAD is detached; expected branch 'main'`; other symbolic branch reports actual branch name and expected `main`; broken/unreadable HEAD reports clearly. HEAD object resolution is also checked separately (`cannot resolve HEAD to a commit`) and skips tag matching when unresolved while still running safe worktree checks.
2. **Worktree clean**: temporarily enters the worktree root (needed by Git status relative-path logic), runs `prepare_repo_settings`, `wt_status_prepare`, `parse_pathspec`, `repo_read_index`, `refresh_index(REFRESH_QUIET|REFRESH_UNMERGED, ...)`, `wt_status_collect`; reports tracked changes and untracked non-ignored files with counts (`working tree is not clean: N tracked change(s), M untracked file(s)`). Ignored files use normal Git exclude rules and do not fail. Bare repositories (`is_bare_repository` or no worktree) skip cleanliness vacuously. Cleans status buffers/pathspec and restores cwd on all paths.
3. **Tag**: iterates all `refs/tags/*` with `REFS_FOR_EACH_INCLUDE_BROKEN` via `refs_for_each_ref_ext`, peels with `reference_get_peeled_oid` (fallback `ref->oid`), counts every ref whose peeled target equals HEAD, and checks `odb_read_object_info == OBJ_TAG`. Reports zero tags, multiple tags with offending names, or a single lightweight tag explicitly; caches the single annotated tag name without `refs/tags/`.

Additional init fix (P2-D1): `normalize_repository_paths()` converts Git's relative gitdir/commondir/graft/index paths to absolute paths and rebuilds the object database after `setup_git_directory_gently`, so refs/tags/status keep working after `harness_git_init` restores the caller's cwd.

### Getters and lifecycle
- `harness_git_stable_commit` / `harness_git_stable_tag` return `-1` and leave `out` empty unless initialized, preflight succeeded, and adapter is still active; on success return `0` with cached values (40-hex commit and tag name without `refs/tags/`). Small output buffers return `-1`.
- Cache/preflight flag reset on new init and deinit; dynamic tag cache freed on deinit/re-init; repeated init while initialized still fails without clobbering active state; deinit idempotent.

### Tests
`provenance_test.c` is a committed C `cc_test` using only fork/execv of the vendored `//third_party/git:git` binary (resolved via `$(rlocationpath ...)` + `TEST_SRCDIR`, no host git/PATH/shell), temp dirs from `mkdtemp` in `TMPDIR`, recursive cleanup, isolated `HOME`/`GIT_CONFIG_NOSYSTEM`/`GIT_CONFIG_GLOBAL`. Each case runs in a forked child; sequential re-init is tested in-process in the success case.

Covered cases:
1. Success and sequential init/deinit/re-init (getters before preflight fail; exact commit/tag; idempotent deinit).
2. Dirty tracked: unstaged and staged changes.
3. Untracked non-ignored failure and committed `.gitignore` ignored-file success.
4. Detached HEAD and non-main branch (`dev`).
5. Tag failures: none, lightweight-only, multiple tags at HEAD.
6. Multi-failure aggregation (wrong branch + untracked file + no tag) with all three lines.
7. Lifecycle/errors: preflight before init, getters before init/preflight, nonexistent init path, repeated init, small error buffer truncation/NUL termination, small output buffer getter failure.
8. Bare repository with branch `main` and annotated tag at HEAD.

## Verification commands and results

All commands used `--workspace_status_command=/bin/true`.

1. `bazel build --workspace_status_command=/bin/true //third_party/git:provenance`
   - Exit code: `0` (`Build completed successfully`).
2. `bazel test --workspace_status_command=/bin/true --test_output=errors --nocache_test_results //third_party/git:provenance_test`
   - Exit code: `0`; `Executed 1 out of 1 test: 1 test passes.`
   - Earlier `--test_output=all` showed: `PASS success_and_reinit`, `PASS dirty_tracked`, `PASS untracked_and_ignored`, `PASS branch_failures`, `PASS tag_failures`, `PASS multi_failure_aggregation`, `PASS lifecycle_and_errors`, `PASS bare_repo`, `All 8 provenance test cases passed.`
3. `bazel build --workspace_status_command=/bin/true //third_party/git/... //tools/workspace_status:workspace_status`
   - Exit code: `0` (`Build completed successfully`).
4. `bazel build --workspace_status_command=/bin/true //:harness_opencode_arm64_deployment //:publish`
   - Exit code: `0` (`Build completed successfully`).
5. `bazel query --output=label '@git//:git_provenance'`
   - Exit code: `0`; output `@git//:git_provenance`.
   - Generated `@git/BUILD.bazel` still has `git_provenance` with `srcs = ["provenance.c"]`, `hdrs = ["provenance.h"]`; installed files are only `provenance.c` and `provenance.h` (no test files).
6. `git status --short | grep '\.sh$'` → no output (no `.sh` files added). Unrelated dirty/untracked files preserved; only Phase 2 files changed/added under `third_party/git` and `.parallel-implement/provenance-adapter/`.
7. `--nocache_test_results` run completed as part of command 2 (exit `0`).

## Review findings and classifications
Loaded `code-review`; reviewed `provenance.c`, `provenance.h`, `provenance_test.c`, `BUILD.bazel` diff. Findings documented in `DEFECTS.md`:
- P2-D1 **High** (fixed): relative repository paths after cwd restore broke refs/index/status; fixed via absolute path normalization + ODB rebuild + worktree-root status cwd.
- P2-D2 **Medium** (fixed): normalize-failure path skipped cwd restore; fixed.
- P2-D3 **Medium** (accepted/deferred): remote validation intentionally Phase 3 scope.
- P2-D4 **Low** (accepted/documented): bare repository worktree check vacuous.
- P2-D5 **Low** (accepted/documented): temporary cwd change during status; single-threaded assumption, restored on all paths.
- P2-D6 **Info**: getter return/lifecycle change matches handoff; docs updated.
- P2-D7 **Info**: pre-existing unrelated dirty files untouched.
No remaining High/Medium defects in Phase 2 scope. Philosophy check: guard clauses at entry points, fail-loud aggregated errors, explicit validated cache state, intentional names, cleanup on all status paths.

## Deviations from handoff
- Added `linkstatic = True` and `linkopts = ["-static"]` to `cc_test` because the hermetic static-musl aarch64 toolchain otherwise fails dynamic linking (`attempted static link of dynamic object libc++.so.1`). This matches existing static C binary targets in the repo.
- Resolved the vendored Git binary for the test via `env = {"PROVENANCE_TEST_GIT_RLOCATION": "$(rlocationpath //third_party/git:git)"}` plus `TEST_SRCDIR` lookup (with `TEST_WORKSPACE` fallback) rather than relying on PATH or host git.
- No other scope deviations.

## Scope notes
- Phase 3 owns remote network validation via Git transport + fake-SSH tests; Phase 2 performs local-only checks and requires no configured remotes or network.
- Phase 4 owns `tools/workspace_status` integration and stamped-release behavior; `tools/workspace_status/*` and `.bazelrc` remain untouched.
