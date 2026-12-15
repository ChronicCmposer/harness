# Phase 4 Report — workspace_status integration, stamped/unstamped modes, end-to-end verification

## Files changed / created

Changed:
- `tools/workspace_status/workspace_status.c` — rewritten as a thin CLI adapter over `//third_party/git:provenance`.
- `tools/workspace_status/BUILD.bazel` — depends on `//third_party/git:provenance`, static linking, and adds the hermetic CLI test.
- `.bazelrc` — default unstamped status command, quoted `build:release` stamped command, updated bootstrap/release comments.
- `third_party/git/BUILD.bazel` — added `//tools/workspace_status:__pkg__` to `provenance_fake_ssh` visibility so the CLI test can use the fake SSH helper (minimal, existing-target exception allowed by the handoff).
- `.parallel-implement/provenance-adapter/DEFECTS.md` — appended Phase 4 findings (P4-D1..P4-D8).

Created:
- `tools/workspace_status/workspace_status_test.c` — hermetic C CLI test.
- `.parallel-implement/provenance-adapter/PHASE4_REPORT.md` — this report.

Untouched: `third_party/git/provenance/*`, `third_party/git/git-module-extension.bzl`, `rules/build_info.bzl`, `MODULE.bazel`, and all unrelated dirty/untracked files. No `.sh` files added; no Rust/rules_rs work added.

## workspace_status CLI behavior

- No arguments = **unstamped default**: prints exactly (to stdout, exit 0), without touching Git state, initializing, or running preflight:
  ```
  STABLE_GIT_TAG v0.0.0
  STABLE_GIT_COMMIT 0000000000000000000000000000000000000000
  ```
- `--stamped` = **release mode**:
  1. `getcwd()`; failure prints a descriptive stderr message and exits nonzero.
  2. `harness_git_init(cwd, error, sizeof error)`; failure prints `workspace_status: <error>`, calls `harness_git_deinit()`, exits nonzero.
  3. `harness_git_preflight(...)`; failure prints the full newline-separated error buffer to stderr, deinits, exits nonzero, and prints no `STABLE_*` lines.
  4. `harness_git_stable_tag` / `harness_git_stable_commit` into 1024/64-byte buffers; failure prints stderr, deinits, exits nonzero.
  5. Prints `STABLE_GIT_TAG <tag>` and `STABLE_GIT_COMMIT <commit>`, deinits, exits 0.
- Unknown args/flags: prints `workspace_status: usage: <argv0> [--stamped]` to stderr and exits 2.
- All vendored-git discovery, `HARNESS_VENDORED_GIT`, `git describe`, fork/exec/pipe/dirent code was removed. The library never prints; the CLI owns stderr.

## .bazelrc

Final provenance lines:
```
# Build provenance: emit STABLE_GIT_TAG / STABLE_GIT_COMMIT through the
# provenance adapter. Default builds are unstamped (placeholder tag/commit);
# `bazel build --config=release ...` runs the strict preflight and stamps the
# validated annotated tag and commit.
# Bootstrap (once, after checkout; no Rust and no vendored Git frontend needed):
#   bazel build --workspace_status_command=/bin/true //tools/workspace_status:workspace_status
build --workspace_status_command=./bazel-bin/tools/workspace_status/workspace_status
build:release --workspace_status_command="./bazel-bin/tools/workspace_status/workspace_status --stamped"
```
The release value is quoted because Bazel's rc parser otherwise treats `--stamped` as a separate Bazel flag; quoting makes Bazel pass the full string to the shell (`/bin/sh -c`), which splits it into the binary and `--stamped`. No `--stamp`, no env-based stamping.

## Hermetic CLI test

`//tools/workspace_status:workspace_status_test` is a static `cc_test` (no shell scripts). It resolves `//tools/workspace_status:workspace_status`, `//third_party/git:git`, and `//third_party/git:provenance_fake_ssh` through runfiles env (`$(rlocationpath ...)` + `TEST_SRCDIR`). Child environment: temp `HOME`/`TMPDIR`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_TERMINAL_PROMPT=0`, `GIT_SSH=<abs fake_ssh>`, `GIT_SSH_VARIANT=ssh`, `PROVENANCE_FAKE_SSH_GIT=<abs vendored git>`, `PATH=/nonexistent`. Fixtures create local repos/bare remotes with the vendored Git binary and push over fake SSH only (no network/sshd/host ssh).

Cases (all pass):
```
PASS unstamped_default
PASS stamped_success
PASS stamped_dirty_worktree
PASS stamped_missing_tag
PASS invalid_flag
All 5 workspace_status test cases passed.
```

## Exact verification commands and results

| # | Command | Exit |
|---|---------|------|
| 1 | `bazel build --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` | 0 |
| 2 | `bazel test --workspace_status_command=/bin/true --test_output=errors --nocache_test_results //third_party/git:provenance_test` | 0 |
| 3 | `bazel test --workspace_status_command=/bin/true --test_output=errors --nocache_test_results //tools/workspace_status:workspace_status_test` | 0 |
| 4 | `bazel build //:harness_opencode_arm64_deployment //:publish` | 0 |
| 5 | `tar -tzf bazel-bin/harness_opencode_arm64_deployment.tar.gz` | 0 |
| 5b | `tar -xOzf bazel-bin/harness_opencode_arm64_deployment.tar.gz BUILD-INFO.txt` | 0 |
| 6 | `bazel run //:publish` | 0 |
| 7 | `bazel build //...` | 1 (pre-existing unrelated analysis failure, see below) |
| 8 | `.bazelrc` contains default + release lines; `bazel build --config=release --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` (parse check, no live SSH) | 0 |
| 10 | `grep -n "HARNESS_VENDORED_GIT\|git describe\|fork\|execv\|pipe(\|dirent\|find_vendored" tools/workspace_status/workspace_status.c` | no matches |

Archive listing (single nested image archive preserved):
```
BUILD-INFO.txt
magic-context.jsonc
tarball.tar
```
Archive `BUILD-INFO.txt`:
```
GIT_TAG=v0.0.0
GIT_COMMIT=0000000000000000000000000000000000000000
```
Publish: `~/Downloads/harness_opencode_arm64_deployment.tar.gz` exists (281,789,856 bytes) and its `BUILD-INFO.txt` is the same placeholder manifest.

`bazel build //...` failure classification: analysis aborts on pre-existing untracked `third_party/*` Rust packages missing `pin.json` referenced by `//third_party:verify_*` (first observed on `third_party/log:pin.json`, then `third_party/miniz_oxide:pin.json`). These directories are untracked and unrelated to Phase 4; all Phase 4 targets build/test cleanly. Logged as P4-D6.

`.bazelrc` / release check: we did not run a real `--config=release` build against the harness repo because it is dirty/untagged with real SSH remotes (would attempt live network). Stamped success/failure behavior is covered hermetically; `--config=release` parsing was verified with the status command overridden.

Other confirmations:
- No `.sh` files added: `git status --porcelain | grep -E '\.sh$'` → none.
- No remaining `HARNESS_VENDORED_GIT`/`git describe`/fork/exec/pipe/dirent helpers in `workspace_status.c`.
- `provenance_sources`/extension and `third_party/git/provenance/*` unchanged in Phase 4; `third_party/git/BUILD.bazel` changed only for fake-SSH visibility.
- `workspace_status` builds statically (`ELF 64-bit LSB executable, ARM aarch64 ... statically linked`).
- Unrelated working-tree changes preserved.

## Code review findings

Reviewed `workspace_status.c`, `workspace_status_test.c`, `tools/workspace_status/BUILD.bazel`, `.bazelrc`, and the `third_party/git/BUILD.bazel` visibility delta across Correctness, Security, Performance, and Style layers.

- P4-D1 (Medium, fixed): unquoted release command value made Bazel reject `--stamped`; fixed with quoting.
- P4-D2 (Medium, fixed): rules_go `go_test` transition repointed `bazel-bin` and broke the next default build; replaced with `cc_test`.
- P4-D3 (Low, fixed): init-failure path now calls `harness_git_deinit()`.
- P4-D4 (Low, documented): minimal visibility grant for `provenance_fake_ssh`.
- P4-D5/P4-D8 (Info, accepted limitations): placeholder defaults; release requires clean/tagged/synced repo + SSH connectivity; fixed 4096-byte error buffer truncates safely.
- P4-D6/P4-D7 (Info): pre-existing unrelated `//...` build failure and unrelated dirty tree preserved.
- Positive observations: guard-clause control flow, fail-loud diagnostics with full preflight error aggregation, library-free-of-stderr separation, hermetic fixtures that forbid host git/ssh/network, and exact-stdout assertions for both modes.

## Deviations from handoff

1. The handoff's literal release line (`... --stamped` unquoted) is not parseable by Bazel; the value is quoted so Bazel passes the full command string to the shell (P4-D1).
2. The CLI test is a C `cc_test` rather than a Go `go_test` (the handoff allowed either). A Go test's transition leaves `bazel-bin` pointing at a config without the status binary and breaks the next default build (P4-D2).
3. `third_party/git/BUILD.bazel` received a minimal visibility addition on `provenance_fake_ssh` (the handoff's allowed exception for a genuinely needed existing target); no rule behavior changed.

## Completion

All Phase 1–4 deliverables are complete. `workspace_status` is a thin provenance-backed CLI with unstamped default and strict `--stamped` release modes; `.bazelrc` has default and release configs; hermetic CLI tests pass; default deployment/publish emit placeholder provenance without touching Git; and no `.sh` files were added while unrelated working-tree changes were preserved.
