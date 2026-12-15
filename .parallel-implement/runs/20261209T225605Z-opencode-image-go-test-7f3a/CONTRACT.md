# Contract — 20261209T225605Z-opencode-image-go-test-7f3a

## Scope
Opencode lane only. The inline glibc mapping in `:opencode_rootfs` (core/BUILD.bazel:252-280) is retained unchanged. No `:opencode_glibc_tar` target is added or kept. `:harness_rootfs`, `:harness_image`, and `@deepseek_harness` are explicitly DEFERRED and MUST NOT be modified (D13: known-broken).

## Shared interfaces
- Target name `//core:opencode_image_test` is retained; the `sh_test` at core/BUILD.bazel:210-233 is replaced in place by a `go_test` of the same name with `srcs = ["opencode_image_test.go"]`.
- The five `args = ["$(rootpath ...)"]` layer paths are retained in image layer order: `:opencode_rootfs`, `:magic_context_plugin_tar`, `:magic_context_onnxruntime_tar`, `:magic_context_model_tar`, `:magic_context_config_tar`.
- `data` keeps the same five targets; `size = "medium"`; `tags = ["local","no-sandbox"]`; `target_compatible_with = ["@platforms//os:linux","@platforms//cpu:aarch64"]`.
- Runfiles resolution uses `TEST_SRCDIR`/`TEST_WORKSPACE` (pattern copied from third_party/verifier.go:63-73); the process CWD is never used to resolve args.
- Diagnostics for missing `bwrap` and for a `bwrap` that cannot create a sandbox are preserved with the same actionable text.
- `core/opencode_image_test.sh` is deleted only after `bazel test //core:opencode_image_test` is green.

## Acceptance criteria
- C1: the Go test stream-extracts all five layers in order, handling the gzip rootfs and raw magic tars (gzip magic byte sniff), reproducing TypeDir/TypeReg/TypeSymlink, modes (0555/0644/01777), and absolute symlink targets; no whole-file buffering of the 344 MB layer or 265 MB binary (D20/D21).
- C2: `bwrap` missing and `bwrap --dev-bind / / true` failure produce the shell test's two diagnostics and fail (D23).
- C3: the P3 marker `MAGIC_CONTEXT_INTRA_OP_THREADS` is present in the matching `dist/transformers.node-*.js` file.
- C4: with a fake `cpu.max` of `200000 100000`, the entrypoint exports `THREADS=2` (anchored regex, CombinedOutput) (D24).
- C5: `/data/models/Xenova/all-MiniLM-L6-v2` is a symlink to the bundled model and the target directory exists.
- C6: `resolution.json` contains `"status":"ready"` and `"pooling":"mean"`.
- C7: an intentionally dangling pre-existing model symlink is repaired by re-running the entrypoint, and the repaired link/target are asserted.
- C8: `/bin/opencode --version` matches `opencode v2\.4\.5` (literal dots, CombinedOutput).
- C9: the ORT probe prints `ORT_OK inputs=input_ids`.
- C10: a pass log names the matched version; the Go doc comment enumerates every check (D30).

## Build policy and verification
- Build policy in AGENTS.md is updated so the canonical test command includes `//core/...` (D28): `bazel test //third_party/... //core/...`. `tools/verify.sh` and README commands mirror it.
- Host dependence of the image test is documented: it needs `bwrap` + unprivileged user namespaces on a linux/aarch64 host; CI should use `--nocache_test_results` when validating host state (D29).

## Design defect disposition (D20–D30)
- D20 (stream extraction / no OOM): fixed by io.Copy streaming and t.TempDir().
- D21 (GNU tar semantics + gzip sniff): fixed by explicit tar type handling, gzip magic sniff, MkdirAll/Chmod, safe path cleaning.
- D22 (in-place target swap, stale .sh/docs): fixed by in-place go_test, delete .sh after green, update references.
- D23 (bwrap diagnostics): fixed by exec.LookPath + sandbox probe with the same messages.
- D24 (regex/exit semantics): fixed by CombinedOutput and anchored regexes.
- D25 (runfiles resolution): fixed by TEST_SRCDIR/TEST_WORKSPACE resolver.
- D26 (host-independent glibc/rootfs tar test): EXPLICIT ACCEPTANCE — the inline glibc mapping is unchanged by this migration; the image test is gated linux/aarch64 and is the coverage boundary. Adding a second host-independent tar test is out of this run's write surface. This acceptance is recorded here per the operator's directive ("host-independent glibc/rootfs tar test or explicit acceptance (D26)").
- D27 (stale optional-tar references): fixed by sweep; no `opencode_glibc_tar` may remain in the repo or this run's artifacts. Prior design outputs are superseded.
- D28 (canonical test policy excludes //core): fixed in AGENTS.md + tools/verify.sh + README.
- D29 (host-dependent caching): documented; no code change required.
- D30 (misleading coverage claim): fixed in the Go doc comment and report.

## Environment Fidelity
EF1: not applicable — non-qualifying run; no privilege/umask boundary is modified by this test migration
EF2: not applicable — non-qualifying run; no sudo/PATH surface is modified
EF3: not applicable — non-qualifying run; no self-matching process pattern
EF4: not applicable — non-qualifying run; no boot-time service
EF5: not applicable — non-qualifying run; no deploy/remote bounded wait
EF6: not applicable — non-qualifying run; existing test diagnostics are preserved
EF7: not applicable — non-qualifying run; no external tool rendering
EF8: not applicable — non-qualifying run; no provisioning prerequisites
EF9: not applicable — non-qualifying run; no readiness/observability surface is modified by this test migration
EF10: not applicable — non-qualifying run; no pacing/egress surface is modified by this test migration
