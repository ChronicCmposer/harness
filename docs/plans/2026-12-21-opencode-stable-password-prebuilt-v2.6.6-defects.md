# Defect Log — Stable OpenCode server password and prebuilt v2.6.6 revert

Format: `D-<phase>-NN` entries with severity (Critical/Major/Minor/Nitpick), phase, date, file/line evidence, root cause, fix or disposition, and regression test reference. Critical and Major defects must be closed before the next phase begins.

## D-01-01 — Minor — Phase 1 — 2026-12-21 — Consistency

- Evidence: `systemd/harness-opencode.service:14,33` still sets/forwards `OPENCODE_AUTH`; `deploy/README.md:251-266`, `docs/opencode-config-migration.md:147,216-223,312`, `core/opencode_mount_test.go:377-382`, and `core/opencode_deployment_auth_test.go` still describe the source-build auth toggle/source-built OpenCode. Active `third_party/opencode/README.md` and `NOTICE` now document the prebuilt v2.6.6 path, the preserved `source_build/` namespace, and that `OPENCODE_AUTH` is not active.
- Category: Consistency.
- Root cause: Phase 1 correctly restores only the prebuilt package and provenance/verifier fixtures; the stage constraints explicitly defer systemd, deploy/operator docs, and auth integration test updates to Phase 4.
- Fix or disposition: Deferred to Phase 4 tasks 4.1-4.4 and Phase 5 provenance audit; not a Phase 1 regression and does not block Phase 2. No other Phase 1 defects found after reviewing the restored pin/module extension/BUILD graph, preserved `manual` namespace, default-target leakage, comment-free Starlark, binary hash/version, and ownership/modes.
- Regression test reference: Phase 4 `//core:opencode_deployment_auth_test`, `//core:opencode_mount_test`, and Phase 1 `//third_party:verifier_test`, `//third_party:verify_opencode`, `//tools/lint/starlark:no_comments`.

## D-02-01 — Minor — Phase 2 — 2026-12-21 — Failure-mode/Edge

- Evidence: `core/opencode_mount_test.go:159-167` invokes `deploy` without `--password-credential-file`; after Phase 2 `deploy` defaults that path to `/etc/opencode/credentials/opencode-password.cred`, so a host run of the mount test (where `bwrap` is available; it is absent in this environment) would create or reuse the real `/etc/opencode/credentials/opencode-password.cred` through the shim instead of a temporary test path.
- Category: Failure-mode/Edge.
- Root cause: Phase 2 constraints explicitly forbid editing `core/` tests in this stage, while plan task 4.2 assigns updating `core/opencode_mount_test.go` to pass a temporary `--password-credential-file` and to make the `systemd-creds` shim handle both credential names.
- Fix or disposition: Deferred to Phase 4 task 4.2 (and plan note: never let tests write to `/etc/opencode/credentials/`); does not block Phase 2 because deploy lifecycle unit tests pass and the mount test is outside this stage's allowed edits. Phase 2 otherwise found no defects after reviewing create/reuse/rotate paths, atomic replacement, permissions/ownership, temp cleanup, redaction, argument spelling, and CLI parsing.
- Regression test reference: Phase 2 `//deploy:deploy_test` (`creates_password_credential_when_missing_and_cleans_plaintext`, `preserves_existing_password_credential_without_invoking_systemd_creds`, `creates_then_rotates_password_credential_with_new_password`, `failed_password_encryption_cleans_temp_and_redacts_secret`, `failed_password_rotation_preserves_existing_credential`, `reports_missing_systemd_creds_for_password_with_remediation`) and Phase 4 `//core:opencode_mount_test`.

## Phase 3

No defects found. Reviewed `core/opencode_password.h` bounds/NUL termination/fd cleanup/environment mutation/conflict/redaction and `core/opencode_password_test.c` unset, empty, valid, missing/unreadable/non-regular, malformed, oversized, max-size, conflict, and secret-redaction cases; `//core:opencode_password_test`, `//core:opencode_entrypoint`, `//core:harness_entrypoint`, and C/Starlark no-comments lint all passed.

## D-04-01 — Major — Phase 4 — 2026-12-21 — Failure-mode/Edge

- Evidence: `core/opencode_mount_test.go` wrote its staged `bin/nativelink` deployment input with `copyTestFile` mode `0644`, while the real deployment archive packages `bin/nativelink` as `0555` (`BUILD.bazel` modes), so the existing `stagedNativelinkBin` mode assertion failed when the test reached staging (`deploy did not stage mode-0555 bin/nativelink: <nil>`). The missing host `bwrap` masked this in normal runs because the test exits at the tool check first.
- Category: Failure-mode/Edge.
- Root cause: The mount test manually reconstructed deployment inputs without reproducing the archive's `bin/nativelink` mode; `copyTestFile` always used `0644`.
- Fix or disposition: Fixed in Phase 4 in `core/opencode_mount_test.go` by explicitly setting the staged `bin/nativelink` input to mode `0555` after copying it; the staged mode now matches the deployment archive while other inputs retain their existing modes. A temporary stub-`bwrap` dry run reached the first real `bwrap` mount invocation with all deploy-staging, staged-unit, credential, and mode assertions passing. The full `//core:opencode_mount_test` run remains environment-blocked by the documented missing host `bwrap` prerequisite, not by a test failure.
- Regression test reference: `//core:opencode_mount_test` `stagedNativelinkBin` mode assertion plus the Phase 4 staged-unit/credential assertions; `//deploy:deploy_test`, `//core:opencode_password_test`, and `//core:opencode_deployment_auth_test`.

## Phase 4

No additional defects found. Reviewed the staged unit's `LoadCredentialEncrypted` names, single-file read-only password mount (`options=ro`), `OPENCODE_PASSWORD_FILE` forwarding, removal of `OPENCODE_AUTH`, preserved `opencode-env` and unrelated mounts/env, temporary credential paths in tests, dual-credential shim name verification and distinct ciphertexts, plaintext-password non-leakage in files/output, prebuilt v2.6.6 always-auth test expectations, docs accuracy, comment-free C/Starlark, and `999:992`/`0660` ownership/modes. D-01-01 and D-02-01 are resolved by Phase 4 tasks 4.1-4.4 and 4.2 respectively; D-04-01 is fixed as above.

## Phase 5

No defects found. Reviewed active provenance/documentation consistency (prebuilt v2.6.6, deploy-managed `opencode-password` credential, entrypoint fail-closed behavior, preserved `source_build/` namespace, no stale active `OPENCODE_AUTH` instructions), worktree hygiene (`999:992` ownership, `0660` files, `0770` new directories, no added comments in C/Starlark/Rust, no active default target references to `source_build` targets, no plaintext credential or build-artifact residue), credential security/redaction, idempotent create/reuse/rotate lifecycle, existing `opencode-env` compatibility, systemd single-file read-only mount wiring, and regression coverage. Final verification: `bazel build //...` passed (242 targets); targeted `--nocache_test_results` tests for deploy/password/deployment/verifier/opencode verifier passed (5/5); C/Starlark no-comments lint passed (2/2); canonical test suite and `bazel run //tools:verify` failed only at the documented missing-host-`bwrap` preflight in `//core:opencode_image_test`, `//core:opencode_mount_test`, `//core:playwright_image_test`, and `//third_party/brave-search-mcp:runtime_test`; `git diff --check` clean; active prebuilt binary sha256 `d5eb9afd279ce040003a899e31dbd872a8cd8c48af4310d259f771623f461712` and `opencode v2.6.6` confirmed. Prior D-01-01, D-02-01, and D-04-01 remain resolved/fixed; no open Critical/Major defects.
