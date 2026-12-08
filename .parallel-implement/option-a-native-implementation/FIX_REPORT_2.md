# Fix report #2 — Option A native implementation

Date: 2026-12-08
Scope: fix the remaining actionable defects from `FIX_REPORT.md` (N1–N3), do a
fresh audit of the prior pass's fixes (D2/D3/D6 and neighbors), then self-review
and classify what remains. `FIX_REPORT.md`, `REPORT.md`, `HANDOFF.md`, and
`DEFECTS.md` are unchanged. **D1 was not touched** (no `third_party/bun`, no
`artifact.tar.gz` change, no D1 remediation changes).

## Summary

| Check | Result |
| --- | --- |
| `bazel build //core:opencode_image` | **pass** |
| `./tools/verify.sh` | **26/26 tests pass, exit 0** |
| `bazel test //core:opencode_image_test --test_output=errors` | **PASSED in 1.9s** |
| `bazel test //core:rootfs_git_test --test_output=errors` | **PASSED in 0.2s** |
| `bazel test //third_party:verifier_test --test_output=errors` | **PASSED** |

Exact final output (last lines):

```text
$ bazel build //core:opencode_image
Target //core:opencode_image up-to-date:
  bazel-bin/core/opencode_image
Build completed successfully, 4 total actions

$ ./tools/verify.sh
... 26 test targets ...
Executed 1 out of 26 tests: 26 tests pass.
VERIFY_EXIT=0

$ bazel test //core:opencode_image_test --test_output=errors
//core:opencode_image_test                                       (cached) PASSED in 1.9s
Executed 0 out of 1 test: 1 test passes.
```

Fixed this pass: **N1, N2, N3**. Prior fixes re-verified: **D2, D3, D6** (plus
D8/D12 spot-checked). Unchanged: **D1** (excluded by instruction), **D9–D11,
D14** (accepted), **D15** (open, re-check on plugin/ORT bump).

## Per-item outcome

| ID | Sev | Status | Files touched | Evidence |
| --- | --- | --- | --- | --- |
| N1 | Low | **Fixed** | `core/opencode_entrypoint.c`, `core/opencode_image_test.sh` | Model-link seeding now uses `lstat()` to distinguish absent / symlink / real entry. Absent → `symlink`; symlink whose `stat()` fails (dangling) → `unlink` + `symlink`; real file/dir or a symlink that already resolves → untouched. Test now (a) asserts the fresh-volume link resolves to the bundled weights, then (b) deletes it, pre-creates `ln -s /nonexistent/dangling-target`, re-runs `/bin/entrypoint` under bwrap, and asserts `readlink` == bundled path and the target directory exists inside the composed rootfs. The test fails against the old `access()`-based code (link stays dangling → `readlink` mismatch). |
| N2 | Low | **Fixed (guard + documented)** | `third_party/opencode-magic-context/opencode-magic-context-module-extension.bzl`, `third_party/opencode-magic-context/README.md` | P3 is applied only to the exact Node/Bun chunk `_TRANSFORMERS` (`transformers.node-*`), never the web or node-wasm chunks. Verified in the generated external repo: `MAGIC_CONTEXT_INTRA_OP_THREADS` / `typeof process` present only in `transformers.node-3zqr6k1w-wzh97fgz.js`; `transformers-web.js` and `transformers-node-wasm.js` contain **0** occurrences. Added a `typeof process !== "undefined" && process.env` guard around the injected read so the snippet is inert even if it ever lands in a browser bundle. Documented the scope in the bzl comment and README P3 row. |
| N3 | Low | **Fixed (diagnostics)** | `core/opencode_image_test.sh` | Two distinct, actionable preflights: missing `bwrap` → install instructions; `bwrap` present but cannot create a sandbox (`bwrap --dev-bind / / true` fails) → userns/CAP_SYS_ADMIN remediation. Both still `exit 1` (deliberately not silently skipped, so a broken CI host is visible). Real coverage when `bwrap` works is unchanged (and was strengthened by the N1 repair scenario). |
| D2 | Med | **Re-verified** | none | `sha256("Xenova/all-MiniLM-L6-v2")` = `6f1b7d47…1bdb`, matching the entrypoint's `.pooling-metadata` key. The seeded `resolution.json` fields satisfy the plugin's `parseCachedMetadata` (`status:"ready"`, `pooling:"mean"`, `normalize:true`, `declared:false`, `reason` string). `MAGIC_CONTEXT_STORAGE_DIR=/data` → `defaultModelCacheDir()` = `/data/models`, confirmed in the bundle. Image test asserts the file exists with `status:ready`/`pooling:mean`. |
| D3 | High | **Re-verified** | none | `evaluateRenderTemplate` accepts N parameters and requires every `%s` argument to name one of them; `TestCheckExtensionMultiParamRenderer` and `TestCheckExtensionRenderArgMustBeParam` pass. `./tools/verify.sh` runs `verify_cpython` green (26/26). |
| D6 | Low | **Re-verified** | none | Entrypoint derives `ceil(quota/period)` from cgroup v2 `cpu.max` (v1 CFS fallback) and exports `MAGIC_CONTEXT_INTRA_OP_THREADS`. Confirmed the plugin passes `session_options` through `createInferenceSession` → `InferenceSession.create(..., {logSeverityLevel, ...session_options})`, so `intraOpNumThreads` reaches ORT. Image test binds a fake `cpu.max` (`200000 100000`) and asserts `THREADS=2`. |
| D8 | Low | **Re-verified** | none | `//third_party/licenses:licenses_tar` is still part of `opencode_image`; image builds. |
| D12 | Low | **Re-verified** | none | `XDG_CONFIG_HOME=/root/.config` still present in `opencode_image` env. |

## Fresh-audit notes (prior pass still holds)

- D2: too neat to be wrong — digest and resolution schema both match the plugin's
  runtime reader (`getCachedLocalEmbeddingPooling` → `parseCachedMetadata`). Since
  the plugin keys on the *model id* (not a directory), `isModelDirectory()` is
  false and the cached resolution record is the path actually consulted; the
  bundled weights carry no `modules.json`, which would otherwise only downgrade
  to the same legacy mean+normalize decision.
- D3: the multi-param generalization is safe — each format argument must appear
  among the renderer's parameter names, and a repeated parameter is allowed.
- D6: the math and the v1/v2 fallbacks are correct; an operator-set env value
  wins (`setenv(..., 0)`), and no quota leaves ORT's default in place.
- No incomplete/incorrect fix found in D2/D3/D6/D8/D12 beyond N1–N3. No regression
  in `rootfs_git_test`.

## Remaining / open defects (not introduced here)

| ID | Sev | Status | Rationale / repro |
| --- | --- | --- | --- |
| D1 | High | Deferred (excluded by instruction) | Human design review in progress. Untouched this pass. |
| D9 | Low | Accepted | Full npm tarball fetch; unchanged. |
| D10 | Low | Accepted | bwrap lacks `/sys`; smoke test mounts a fake cgroup for D6. Unchanged. |
| D11 | Low | Accepted | `$schema` editor hint only; not fetched. Unchanged. |
| D14 | Low | Accepted | Debian bookworm glibc 2.36 satisfies current OpenCode/ORT needs. |
| D15 | Low | Open | ORT `1.30.0` matches the plugin's optional dependency today; re-pin on every plugin bump. |

### Behavior note introduced by the N1 fix

The repair only triggers for a symlink whose target does not resolve. A symlink
that resolves (e.g. an operator-provided override) or a real model
file/directory is left untouched; a fresh volume still gets the link. This is
intentionally more conservative than "always unlink a symlink" so an explicit
operator override is not clobbered.

### Deferred / out of scope (judged not worth changing)

- `resolution.json` is still only written when absent (`access(path, F_OK)`).
  A *partial/corrupt* pre-existing record is not rewritten. This is a separate,
  much lower-likelihood case than N1 and repairing it would require validating
  arbitrary pre-seeded JSON; not part of the reported defect. Repro: pre-create
  a truncated `resolution.json`, boot, observe it is kept (the plugin then falls
  back to its legacy mean-pooling path rather than failing).
- N3 remains a hard failure rather than a Bazel skip: Bazel has no portable
  skip, and silently exiting 0 would hide a broken CI sandbox. Clear
  remediation text was chosen instead.

## Assumptions / risks

- The N1 dangling-link scenario runs the entrypoint twice; the second run proves
  repair works even when the pooling `resolution.json` already exists (the link
  logic is independent of the early-return for the resolution file).
- The N2 guard is defense-in-depth: P3 is still applied to exactly one chunk by
  filename, so p3 cannot appear in web/WASM output today; the guard only matters
  if the patch target ever changes. The patch still fails loudly if its anchor
  stops matching exactly once.
- Full OpenCode session execution (provider credentials), a real mounted `/data`
  volume, and non-root runtime were not exercised; D5 documents the root/volume
  contract.
