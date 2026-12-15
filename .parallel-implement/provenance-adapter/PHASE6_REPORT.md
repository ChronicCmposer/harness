# Phase 6 Report — Policy Out of `@git` Overlay; Local Generic Git Bridge

Date: 2026-12-15
Repo: `/var/lib/opencode/dev/harness` — Bazel 9.3.3, bzlmod-only, no `WORKSPACE`.

## 1. Summary

Phase 6 moved **all repository-specific provenance policy** out of the `@git`
external repository and into the current repository. `@git` now exposes only
the compiled Git library (`@git//:git_lib`) and its normal generic Git targets;
a new policy-free bridge in the main repository (`//:git_bridge`) links against
`@git//:git_lib`, and `//:provenance` implements the five-function provenance
API purely on top of that bridge. The previous overlay installation of
`provenance.c`/`provenance.h`, the `provenance_sources` filegroup, the
extension `provenance` attr, and the generated `@git//:git_provenance` target
were removed.

## 2. Files created / changed / removed

### Created
- `third_party/git/git_copts.bzl` — exports `GIT_COMMON_COPTS`, the single
  shared list of Git compile options/defines loaded by both the module
  extension and root `BUILD.bazel`.
- `third_party/git/git_bridge.h` — standalone C/C++-compatible public ABI for
  the generic Git bridge (no Git internal headers/types).
- `third_party/git/git_bridge.c` — generic Git integration: runtime/repo
  open/close, path normalization, env/cwd restore, HEAD ref/oid, tags peeled
  to HEAD, worktree status counts, remote enumeration, and fork-isolated
  remote ref query. Contains no provenance policy.
- `.parallel-implement/provenance-adapter/PHASE6_REPORT.md` — this report.

### Changed
- `BUILD.bazel` (root) — root deployment/publish targets only; the temporary
  root `//:git_bridge`/`//:provenance` targets were moved to their proper
  packages (see follow-up addendum: `//third_party/git:git_bridge` and
  `//tools/workspace_status:provenance`).
- `third_party/git/provenance/provenance.c` — rewritten as pure policy using
  only standard headers + `provenance.h` + `git_bridge.h`; all Git includes,
  types, `the_repository`, refs/transport/status/ODB/fork code removed.
  Preserves the five-function API, error wording, aggregation, truncation,
  cache/getter preconditions, and lifecycle semantics.
- `third_party/git/git-module-extension.bzl` — loads `GIT_COMMON_COPTS` from
  the shared `.bzl`, renders it into generated `@git/BUILD.bazel`, and no
  longer has the `provenance` repository attr, allowlist installation loop, or
  generated `git_provenance` library.
- `third_party/git/BUILD.bazel` — removed `provenance_sources` filegroup;
  owns the `//third_party/git:git_bridge` cc_library (deps
  `@git//:git_lib`), exports `git_copts.bzl` and
  `provenance/provenance.c/.h`; compatibility alias
  `//third_party/git:provenance` points to
  `//tools/workspace_status:provenance`; `provenance_test` deps now
  `//tools/workspace_status:provenance`; keeps `provenance_fake_ssh` and test
  data unchanged.
- `tools/workspace_status/BUILD.bazel` — owns the
  `//tools/workspace_status:provenance` cc_library (deps
  `//third_party/git:git_bridge`); `workspace_status` depends on
  `:provenance`.
- `.parallel-implement/provenance-adapter/DEFECTS.md` — appended Phase 6
  findings P6-D1..P6-D7 and marked D2 overlay wiring superseded/resolved by
  Phase 6.

### Unchanged (behavior preserved)
- `third_party/git/provenance/provenance.h` public signatures/docs unchanged.
- `third_party/git/provenance/provenance_test.c`,
  `tools/workspace_status/workspace_status_test.c`,
  `tools/workspace_status/workspace_status.c`, `third_party/git/provenance/fake_ssh.c`
  unchanged.
- `.bazelrc` default + quoted release lines unchanged; deployment/publish
  archive layout and `rules/build_info.bzl` unchanged.

### Removed from overlay / `@git`
- `@git` no longer installs `provenance.c`/`provenance.h` or any
  `git_bridge.c/.h`; generated `@git/BUILD.bazel` has no `git_provenance`
  target and no provenance/bridge files. Only generic Git targets (including
  `git_lib`) remain.

## 3. Current-repo bridge API surface and ownership

Public header `third_party/git/git_bridge.h` uses standard C types and fixed
hex buffers (`GIT_BRIDGE_OID_HEX_MAX` 64, `GIT_BRIDGE_OID_HEX_SIZE` 65):

- Lifecycle:
  - `struct git_bridge_repo *git_bridge_open(const char *repo_path, char *error, size_t error_size);`
  - `void git_bridge_close(struct git_bridge_repo *repo);`
    Opaque single-instance handle (Git runtime is process-global); close is
    idempotent/null-safe and passing NULL still releases process-global Git
    repository state and restores env, preserving old deinit cleanup.
- HEAD:
  - `int git_bridge_head_symbolic(repo, int *is_symbolic, char *ref_name, size_t ref_name_size, error, error_size);`
    returns 0 with `is_symbolic=1` + full ref name, or `is_symbolic=0` for
    detached; generic failure otherwise.
  - `int git_bridge_resolve_head(repo, char *out_oid, size_t out_oid_size, error, error_size);`
- Tags peeled to HEAD:
  - `int git_bridge_tags_at_head(repo, const char *head_oid_hex, struct git_bridge_tag_list *out, error, error_size);`
    returns `{name, oid, peeled_oid, is_annotated}` for every tag whose peeled
    object equals the given commit (lightweight included); policy decides
    cardinality/annotated requirement.
  - `void git_bridge_tags_free(struct git_bridge_tag_list *list);`
- Worktree status:
  - `int git_bridge_worktree_status(repo, struct git_bridge_status *out, error, error_size);`
    returns `{is_bare, collected, tracked_changes, untracked_files}` with
    tracked staged/unstaged + untracked non-ignored counts, ignored excluded,
    bare/no-worktree marked bare/vacuous; policy decides cleanliness.
- Remotes:
  - `int git_bridge_list_remotes(repo, struct git_bridge_remote_list *out, error, error_size);`
    returns `{name, fetch_urls[], fetch_url_count}` per configured remote;
    policy decides presence/cardinality.
  - `void git_bridge_remotes_free(struct git_bridge_remote_list *list);`
- Remote ref query:
  - `int git_bridge_query_remote_refs(repo, const char *remote_name, struct git_bridge_remote_refs *out, error, error_size);`
    runs `remote_get`/`transport_get`/`transport_get_remote_refs`/
    `transport_disconnect` in a forked child with captured stderr (unlinked
    temp file), returning all non-null advertised refs `{name, oid}` over a
    length-prefixed pipe; operational failure returns sanitized child reason in
    `error`. Policy selects/comparses refs.
  - `void git_bridge_remote_refs_free(struct git_bridge_remote_refs *refs);`

Ownership: handle valid until close; all result lists are caller-owned and
released by the matching `*_free` (null-safe/idempotent). Allocation failures
in untrusted protocol parsing are checked and partial lists freed; Git-side
construction follows Git allocation semantics. Public header contains no Git
headers/types.

## 4. Policy refactor

`third_party/git/provenance/provenance.c` now contains only:
- init/deinit/getter/cache/lifecycle wiring over `git_bridge_*`;
- policy checks: branch must be `main`/not detached, clean worktree including
  untracked non-ignored (ignored allowed, bare vacuous), exactly one annotated
  tag at HEAD, at least one remote with exactly one fetch URL each, and
  per-remote ref comparisons for `refs/heads/main`, `refs/tags/<tag>` at the
  local annotated tag object OID, and `refs/tags/<tag>^{}` at HEAD;
- newline-separated aggregation/truncation with exact prior wording and
  validation cache only on success.

No Git symbols/includes remain in `provenance.c` (verified by grep; only the
word "transport" appears in a comment about reachability).

## 5. Target graph

- `//third_party/git:git_bridge` → `@git//:git_lib` (plus its transitive Git
  headers/regex/curl/openssl/zlib from `@git//:git_lib`);
  `bazel query 'deps(//third_party/git:git_bridge, 1)'` shows `@git//:git_lib`
  as the only `@git` library dependency.
- `//tools/workspace_status:provenance` → `//third_party/git:git_bridge` (no
  direct `@git` deps).
- `//tools/workspace_status:workspace_status` → `:provenance`.
- `//third_party/git:provenance_test` →
  `//tools/workspace_status:provenance`; data `//third_party/git:git` +
  `provenance_fake_ssh`.
- Compatibility alias `//third_party/git:provenance` →
  `//tools/workspace_status:provenance`.
- `//third_party/git:git`, `git-remote-http` still alias `@git` targets;
  `@git//:git_lib` unchanged.

## 6. Verification commands, exit codes, results

All from `/var/lib/opencode/dev/harness` unless noted.

| # | Command | Exit | Result |
|---|---|---|---|
| 1 | `bazel build --workspace_status_command=/bin/true //:git_bridge //:provenance //tools/workspace_status:workspace_status` | 0 | `Build completed successfully` |
| 2 | `bazel build --workspace_status_command=/bin/true //third_party/git:git //third_party/git:git-remote-http //third_party/git:provenance` | 0 | `Build completed successfully` |
| 3 | Inspect generated `@git/BUILD.bazel` and external repo: `grep -n "git_provenance\|provenance\|git_bridge"` and `ls` for those files | 1 (no matches) | `@git//:git_lib` exists; no `git_provenance`, no `provenance.c/.h`, no `git_bridge.c/.h`; only generic Git targets remain |
| 4 | `bazel test --workspace_status_command=/bin/true --test_output=all --nocache_test_results //third_party/git:provenance_test //tools/workspace_status:workspace_status_test` | 0 | `Executed 2 out of 2 tests: 2 tests pass`; `--test_output=all` shows all 17 provenance cases PASS and all 5 workspace_status cases PASS (17 + 5) |
| 4b | Optional `--run_under="strace -f -e trace=network,execve -o /tmp/phase6_strace.log"` test run | 0 | Both tests passed; log inside sandbox was not retained, so syscall counts were not re-measured. Hermeticity unchanged from P5-D3: `PATH=/nonexistent`, fake SSH, `GIT_EXEC_PATH` to vendored Git, temp `HOME`, isolated Git config |
| 5a | `file bazel-bin/tools/workspace_status/workspace_status` | 0 | `ELF 64-bit LSB executable, ARM aarch64 ... statically linked` |
| 5b | `bazel query 'deps(//:git_bridge, 1)'` | 0 | Shows `//:git_bridge` → file labels + `@git//:git_lib` (no other `@git` business targets) |
| 5c | `bazel query 'deps(//:provenance, 1)'` | 0 | Shows `//:provenance` → `//:git_bridge` (+ its source/header labels), no direct `@git` deps |
| 6a | `bazel build //:harness_opencode_arm64_deployment //:publish` | 0 | `Build completed successfully` |
| 6b | `tar -tzf bazel-bin/harness_opencode_arm64_deployment.tar.gz` | 0 | Contains `BUILD-INFO.txt`, `config/...`, `deploy`, `plugins/...`, single nested `tarball.tar` |
| 6c | `tar -xOzf bazel-bin/harness_opencode_arm64_deployment.tar.gz BUILD-INFO.txt` | 0 | Exactly `GIT_TAG=v0.0.0` and `GIT_COMMIT=0000000000000000000000000000000000000000` |
| 6d | `bazel run //:publish` | 0 | Published `/var/lib/opencode/Downloads/harness_opencode_arm64_deployment.tar.gz`; placeholder manifest confirmed |
| 7 | `bazel build --workspace_status_command=/bin/true //third_party/git/... //tools/workspace_status/... //:harness_opencode_arm64_deployment //:publish` | 0 | `Found 12 targets... Build completed successfully` |
| 8 | `bazel build //...` | 0 | `Found 152 targets... Build completed successfully`; no provenance/bridge/workspace_status failures; previous `pin.json` analysis failures did not reproduce in this run |
| 9 | `bazel build --config=release --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` | 0 | Release config parses; `.bazelrc` lines 21-22 unchanged (default + quoted release command) |
| 10a | `grep -nE '#include "(git-compat-util\|repository\|setup\|refs\|transport\|wt-status\|object-name\|hex\|strbuf\|remote)\.h"' third_party/git/provenance/provenance.c` | 1 | No matches |
| 10b | `grep -nE 'refs/heads/main\|exactly one\|v0\.0\.0\|annotated tag\|working tree\|no configured remotes\|expected' third_party/git/git_bridge.c third_party/git/git_bridge.h` | 1 | No matches |
| 10c | `git status --porcelain \| grep -E '\.sh$'` | 1 | No `.sh` files added |
| 10d | Inspect overlay/extension/generated `@git`: no `provenance_sources`, `provenance` attr, generated `git_provenance`, or bridge/provenance production file in `@git` | — | Confirmed; overlay contains only the four generated Git headers |
| 10e | Compile-flag parity: `bazel query --output=build //:git_bridge` vs `bazel query --output=build @git//:git_lib` `copts` | 0 | Byte-identical copts lists; shared `GIT_COMMON_COPTS` source |

Test case output captured:
- Provenance 17 PASS: `success_and_reinit`, `dirty_tracked`,
  `untracked_and_ignored`, `branch_failures`, `tag_failures`,
  `multi_failure_aggregation`, `lifecycle_and_errors`, `bare_repo`,
  `remote_no_remotes`, `remote_url_counts`, `remote_missing_main`,
  `remote_wrong_main`, `remote_missing_tag`, `remote_wrong_tag_object`,
  `remote_partial_failures`, `remote_transport_failure`,
  `combined_local_remote_failures`.
- workspace_status 5 PASS: `unstamped_default`, `stamped_success`,
  `stamped_dirty_worktree`, `stamped_missing_tag`, `invalid_flag`.

## 7. Review findings / classifications

Full diff review (bridge ABI/ownership, cleanup/error paths, fork/stderr
handling, copts parity, absence of Git internals in policy):

- High: none.
- Medium: none open (no production defects found; all fixes applied before
  report).
- Low: **P6-D2** root package boundary required `exports_files` + `includes`
  wiring to reference subpackage sources (resolved); **P6-D4** dynamic
  length-prefixed remote-ref protocol with caps/partial cleanup (accepted and
  verified by all remote tests).
- Info: **P6-D1** policy removed from overlay into main repo (resolved);
  **P6-D3** shared copts `.bzl` with self-contained generated `@git` BUILD
  (parity verified); **P6-D5** opaque handle/results ownership and
  `git_bridge_close(NULL)` cleanup semantics (documented); **P6-D6** inherited
  accepted limitations; **P6-D7** `//...` exit 0 in this run vs prior P4-D6/P5-D6
  classification (unrelated tree state, not a Phase 6 defect).

## 8. Deviations from handoff

- Root `BUILD.bazel` targets use `//third_party/git:...` file labels in
  `srcs`/`hdrs` rather than path strings, because Bazel forbids the root package
  from directly naming files in subpackage `third_party/git/`. The required
  `cc_library` targets themselves are in root `BUILD.bazel`; the subpackage only
  exports the four source/header files and `git_copts.bzl`.
- Added `includes = ["third_party/git"]` / `["third_party/git/provenance"]` on
  the root libraries so the existing flat `#include "provenance.h"` and
  `#include "git_bridge.h"` statements work without editing source include
  spelling.
- Kept compatibility alias `//third_party/git:provenance` → `//:provenance`
  (allowed by handoff) while updating all consumers to `//:provenance`.
- Shared copts approach used (preferred), with `GIT_COMMON_COPTS` rendered
  into generated `@git/BUILD.bazel` via `json.encode` rather than having `@git`
  load the main-repo `.bzl` (keeps external repo self-contained).

## 9. Confirmations

- No `.sh` files created; no shell-based tools/tests added.
- No Rust added and no `rules_rs` reintroduced.
- No `.bazelrc` semantics change; `workspace_status.c` CLI behavior unchanged;
  `rules/build_info.bzl`, `tools/build_info/build_info_writer.go`, and
  deployment/publish archive layout unchanged.
- No `git checkout`, `git reset`, or `git clean` run; unrelated pre-existing
  dirty/untracked files (including unrelated `third_party/*` Rust crate dirs)
  preserved untouched.
- Public provenance API/signature and error semantics preserved; tests 17 + 5
  pass; deployment/publish manifest remains placeholder-stamped as required.


## 10. Follow-up addendum — target relocation

After the initial Phase 6 completion, the temporary root targets were moved to
their owning packages:

- `//third_party/git:git_bridge` now owns `git_bridge.c`/`git_bridge.h` in
  `third_party/git/BUILD.bazel` (`copts = GIT_COMMON_COPTS`,
  `includes = ["."]`, deps `@git//:git_lib`).
- `//tools/workspace_status:provenance` now owns the policy library in
  `tools/workspace_status/BUILD.bazel` (`srcs`/`hdrs` reference the exported
  `//third_party/git:provenance/provenance.{c,h}` labels,
  `includes = ["../../third_party/git/provenance"]`, deps
  `//third_party/git:git_bridge`).
- Root `BUILD.bazel` reverted to deployment/publish targets only (no
  `rules_cc`/`git_copts.bzl` loads, no cc_library targets).
- Consumers updated: `workspace_status` → `:provenance`;
  `provenance_test` → `//tools/workspace_status:provenance`; compatibility
  alias `//third_party/git:provenance` → `//tools/workspace_status:provenance`.

Verification after relocation (all from repo root):

| Command | Exit | Result |
|---|---|---|
| `bazel build --workspace_status_command=/bin/true //third_party/git:git_bridge //tools/workspace_status:provenance //tools/workspace_status:workspace_status` | 0 | `Build completed successfully` |
| `bazel test --workspace_status_command=/bin/true --test_output=all --nocache_test_results //third_party/git:provenance_test //tools/workspace_status:workspace_status_test` | 0 | 17 provenance + 5 workspace_status cases PASS |
| `bazel build --workspace_status_command=/bin/true //third_party/git:git //third_party/git:git-remote-http //third_party/git:provenance //:harness_opencode_arm64_deployment //:publish` | 0 | `Build completed successfully` |
| `bazel query 'deps(//third_party/git:git_bridge, 1)'` | 0 | Only `@git//:git_lib` Git dependency |
| `bazel query 'deps(//tools/workspace_status:provenance, 1)'` | 0 | `//third_party/git:git_bridge` dependency, no direct `@git` dep |
| Compare `copts` of `//third_party/git:git_bridge` vs `@git//:git_lib` | 0 | Identical (md5 match) |
| `file bazel-bin/tools/workspace_status/workspace_status` | 0 | ARM aarch64 statically linked |
| `bazel build //...` | 0 | 156 targets, success |
| `bazel build --config=release --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` | 0 | Release config parses |
