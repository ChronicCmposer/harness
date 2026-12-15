# Phase 3 Report — Remote Preflight, Transport Isolation, and Fake-SSH Tests

> **Reconstruction note (Phase 5):** The original `PHASE3_REPORT.md` was missing when Phase 5 began, and the expected Phase 3 defect rows (`P3-D1`–`P3-D7`) were absent from `DEFECTS.md`. This report was reconstructed in Phase 5 from the audited Phase 3 code (`provenance.c`, `provenance.h`, `fake_ssh.c`, `provenance_test.c`, `third_party/git/BUILD.bazel`) and Phase 5 re-verification. Original Phase 3 historical test logs were not available; all verification results below are explicitly Phase 5 re-runs and are not presented as original Phase 3 logs.

## Implementation summary

### Remote preflight (`third_party/git/provenance/provenance.c`)
- `check_remotes` enumerates every configured remote with `for_each_remote`, rejects zero configured remotes, and requires exactly one fetch URL (`remote->url.nr == 1`) per remote. Remotes with zero or multiple fetch URLs fail with an explicit per-remote message.
- Each valid remote is queried through Git's normal transport machinery (`transport_get` + `transport_get_remote_refs`) via `probe_remote_refs`. SSH URLs therefore resolve the SSH command from `GIT_SSH_COMMAND`, `core.sshCommand`, `GIT_SSH`, or `ssh`.
- `check_remote_refs` compares advertised refs against local expectations:
  - `refs/heads/main` equals the local HEAD commit;
  - `refs/tags/<tag>` equals the local annotated tag object OID;
  - peeled `refs/tags/<tag>^{}` equals the local HEAD commit.
  Comparisons whose local expectation is unavailable (e.g. no local tag/HEAD) are skipped while fetch-URL and transport checks still run.
- All local and per-remote failures are appended to the shared `error_accumulator`, newline-separated, with guaranteed NUL termination and safe truncation.

### Remote query isolation
- Git's transport layer calls `die()` on connection failures. `probe_remote_refs` therefore runs in a forked child (`run_remote_probe`).
- The child redirects stdout to `/dev/null`, redirects stderr to an immediately-unlinked `mkstemp` diagnostics file under `TMPDIR` (or `/tmp`), and writes a fixed-size probe struct through a pipe. The parent reads the probe, waits for the child, captures/sanitizes child stderr, reports a descriptive per-remote failure on nonzero exit/signal/incomplete transfer, and continues with the remaining remotes.
- A child `die()` cannot terminate or corrupt the caller process; transport failures are reported as `remote '<name>' query failed: <reason>`.

### API and lifecycle
- The five public functions in `provenance.h` are unchanged: `harness_git_init`, `harness_git_preflight`, `harness_git_stable_commit`, `harness_git_stable_tag`, `harness_git_deinit`.
- Header documentation covers local + remote checks, error aggregation, fork isolation, and getter requirements. Getters succeed only after init plus successful preflight; deinit is idempotent; re-init after deinit works.

### Fake-SSH test helper (`third_party/git/provenance/fake_ssh.c`)
- Test-only executable used through `GIT_SSH` (no-shell variant) for `ssh://` remotes.
- Handles Git's `-G` SSH variant probe, skips SSH options/host arguments, parses the shell-quoted remote command (`git-upload-pack` / `git-receive-pack` + path), and directly `execv`s the vendored Git binary named by `PROVENANCE_FAKE_SSH_GIT` with the appropriate service subcommand. No shell, no host ssh, no network.
- Not part of `provenance_sources` and never installed into the generated `@git` repository.

## Files

### Created
- `third_party/git/provenance/fake_ssh.c` — test-only fake SSH transport shim.
- `.parallel-implement/provenance-adapter/PHASE3_REPORT.md` — reconstructed in Phase 5 (original missing).

### Modified
- `third_party/git/provenance/provenance.c` — remote checks, fork-isolated probes, per-remote diagnostics, remote error aggregation, and lifecycle/cache integration.
- `third_party/git/provenance/provenance.h` — documented remote validation and transport behavior; five signatures unchanged.
- `third_party/git/provenance/provenance_test.c` — added hermetic remote fixtures/cases (17 total cases).
- `third_party/git/BUILD.bazel` — added `cc_binary(name = "provenance_fake_ssh", ...)` and wired `provenance_test` `data`/`env` (`PROVENANCE_TEST_GIT_RLOCATION`, `PROVENANCE_FAKE_SSH_RLOCATION`). Current audited file also carries the Phase 4 visibility grant `//tools/workspace_status:__pkg__` on `provenance_fake_ssh`.
- `.parallel-implement/provenance-adapter/DEFECTS.md` — Phase 5 reconstructed `P3-D1`–`P3-D7` rows (clearly marked as reconstructed).

### Not installed / unchanged wiring
- `third_party/git/BUILD.bazel` `provenance_sources` remains the explicit allowlist of only `provenance/provenance.c` and `provenance/provenance.h`.
- `third_party/git/git-module-extension.bzl` installs only `provenance.c` and `provenance.h` flat into `@git`; tests and `fake_ssh.c` are never installed.

## Test setup and coverage

`provenance_test.c` resolves the vendored `//third_party/git:git` binary and `//third_party/git:provenance_fake_ssh` through runfiles env/rlocation. It creates isolated temp roots under `TMPDIR`, sets a temp `HOME`, `GIT_CONFIG_NOSYSTEM=1`, `GIT_CONFIG_GLOBAL=/dev/null`, `GIT_TERMINAL_PROMPT=0`, `GIT_SSH=<fake_ssh>`, `GIT_SSH_VARIANT=ssh`, `PROVENANCE_FAKE_SSH_GIT=<vendored git>`, and `PATH=/nonexistent`. Each case runs in a forked child. Remote fixtures use local bare repos addressed by `ssh://git@example.invalid<path>` and pushed through the fake SSH helper only.

Current 17 cases (all pass in Phase 5 re-run):

```
PASS success_and_reinit
PASS dirty_tracked
PASS untracked_and_ignored
PASS branch_failures
PASS tag_failures
PASS multi_failure_aggregation
PASS lifecycle_and_errors
PASS bare_repo
PASS remote_no_remotes
PASS remote_url_counts
PASS remote_missing_main
PASS remote_wrong_main
PASS remote_missing_tag
PASS remote_wrong_tag_object
PASS remote_partial_failures
PASS remote_transport_failure
PASS combined_local_remote_failures
All 17 provenance test cases passed.
```

Phase 5 audit note (P5-D3): the tests originally still executed host `/bin/git` for Git child subcommands because vendored Git is compiled with `GIT_EXEC_PATH=/bin`. Phase 5 added `set_vendored_exec_path()` in both test binaries to point `GIT_EXEC_PATH` at the resolved vendored Git directory; strace re-verification showed only vendored Git/fake_ssh/test/workspace_status executables and zero network syscalls.

## Verification (Phase 5 re-verification, exact commands)

| Command | Exit | Key result |
|---------|------|------------|
| `bazel build --workspace_status_command=/bin/true //tools/workspace_status:workspace_status` | 0 | `Build completed successfully` |
| `bazel test --workspace_status_command=/bin/true --test_output=errors --nocache_test_results //third_party/git:provenance_test //tools/workspace_status:workspace_status_test` | 0 | 2/2 tests pass; 17 provenance + 5 workspace_status cases pass |
| `bazel test --workspace_status_command=/bin/true --nocache_test_results --test_output=all --run_under="strace -f -e trace=network,execve" //third_party/git:provenance_test //tools/workspace_status:workspace_status_test` | 0 | Tests pass; execve targets are test binaries + vendored Git + fake_ssh + workspace_status; host `/bin/git` count 0; network syscall count 0 |
| `bazel build //third_party/git/... //tools/workspace_status/... //:harness_opencode_arm64_deployment //:publish` | 0 | `Build completed successfully` |
| `diff <output_base>/external/+git+git/provenance.c third_party/git/provenance/provenance.c` and same for `.h` | 0 | Byte-identical; no test/fake_ssh files installed |
| `grep -n "HARNESS_VENDORED_GIT\|git describe\|fork\|execv\|pipe(\|dirent\|find_vendored" tools/workspace_status/workspace_status.c` | 1 (no matches) | No banned helpers in CLI |

## Review findings and classifications

Phase 5 reconstructed the missing Phase 3 rows as `P3-D1`–`P3-D7` in `DEFECTS.md`, explicitly marked as reconstructed:
- P3-D1 Medium (resolved): remote checks across all configured remotes.
- P3-D2 Medium (resolved): fork isolation for Git `die()` and per-remote diagnostics.
- P3-D3 Medium (resolved/verified): test-only fake SSH + local vendored Git fixtures; Phase 5 P5-D3 closed the host `/bin/git` child leak.
- P3-D4 Low (verified): newline-separated error aggregation with safe truncation.
- P3-D5 Low (verified): remote configuration/ref edge-case coverage.
- P3-D6 Medium (resolved): closes P2-D3 remote-validation deferral.
- P3-D7 Info (verified): Phase 3 scope boundary kept separate from Phase 4 CLI wiring.

No High/Medium defects remain open in provenance/workspace-status scope.

## Deviations

- Fake SSH helper is a test-only `cc_binary` outside `provenance_sources`, so it is excluded from the generated `@git` repository.
- Tests use static linking (`linkstatic = True`, `linkopts = ["-static"]`) to match the hermetic static-musl aarch64 toolchain.
- Tests resolve the vendored Git and fake-SSH binaries via Bazel runfiles env/rlocation instead of PATH or host tools.
- The Phase 5 `GIT_EXEC_PATH` override in both test binaries is an audit-driven hermeticity fix (P5-D3).

## Phase 4 boundary

Phase 4 owns `tools/workspace_status/workspace_status.c`, `tools/workspace_status/workspace_status_test.c`, `tools/workspace_status/BUILD.bazel`, `.bazelrc`, and deployment/publish manifest wiring. Phase 3 code does not implement or modify the `workspace_status` CLI or release configuration; the only cross-phase `third_party/git/BUILD.bazel` note is the Phase 4 visibility grant on `provenance_fake_ssh` for `//tools/workspace_status`.
