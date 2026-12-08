# Fix report — Option A native implementation

Date: 2026-12-08
Scope: fix the open defects from `DEFECTS.md`, then self-review and classify
what remains. `REPORT.md` and `HANDOFF.md` are unchanged.

## Summary

| Check | Before | After |
| --- | --- | --- |
| `bazel build //core:opencode_image` | pass | **pass** |
| `./tools/verify.sh` | 25/26; `verify_cpython` failed | **26/26 pass** |
| `bazel test //core:opencode_image_test` (new) | none | **pass** |

Fixed: **D2, D3, D4 (documented), D5 (documented), D6, D7, D8, D12**.
Deferred with evidence: **D1**. Unchanged accepted/open: **D9–D11, D14, D15**
(D13 was already fixed before this pass).

The image still builds and the native path is intact: the new image smoke test
composes the real tar layers and, under `bwrap`, runs `/bin/opencode --version`,
loads `onnxruntime-node`, and creates a session from the bundled q8 model
(`ORT_OK inputs=input_ids,...`).

Exact final commands/results:

```text
$ bazel build //core:opencode_image
Build completed successfully

$ ./tools/verify.sh
bazel build //...            PASS
bazel test //third_party/... 26 tests pass
  PASS //third_party:verify_cpython   (was FAIL)

$ bazel test //core:opencode_image_test --test_output=errors
PASSED in 2.0s
```

## Per-defect outcome

| ID | Sev | Status | Files touched | Verification evidence |
| --- | --- | --- | --- | --- |
| D1 | High | **Deferred** | none | See rationale below; no safe faithful rebuild exists from the npm tarball alone. |
| D2 | Med | **Fixed** | `core/opencode_entrypoint.c`, `core/opencode_image_test.sh` | Entrypoint now creates `/data/models/Xenova/all-MiniLM-L6-v2 -> <plugin>/models/...` and writes `.pooling-metadata/<sha256>/resolution.json` (mean+normalize, `declared:false`). `opencode_image_test` asserts both (`test -L` + `"status":"ready"`). |
| D3 | High | **Fixed** | `third_party/verifier.go`, `third_party/verifier_test.go` | `evaluateRenderTemplate` now accepts N parameters and requires each `%s` arg to name one of them (a parameter may repeat). Added `TestCheckExtensionMultiParamRenderer` and `TestCheckExtensionRenderArgMustBeParam`. `verify_cpython` and `verifier_test` pass. |
| D4 | Med | **Fixed (documented)** | `third_party/glibc-userland/{bzl,README.md}`, `third_party/onnxruntime-node/{bzl,README.md}`, `README.md` | Documented the host-tool prerequisite (`dpkg-deb` or `ar`+`tar`+`sh`; GNU `tar`). Extensions now fail early with the missing-tool name. Downloads remain SHA-256-verified. |
| D5 | Med | **Fixed (documented)** | `deploy/README.md` | Documented: image runs as root (uid/gid 0); rootfs/plugin are read-only root-owned; `/data` is the only writable volume and must be owned by uid 0. Non-root would require chowning the rootfs/plugin tree. |
| D6 | Low | **Fixed** | `core/opencode_entrypoint.c`, `third_party/opencode-magic-context/opencode-magic-context-module-extension.bzl`, `third_party/opencode-magic-context/README.md`, `core/opencode_image_test.sh` | Entrypoint derives CPU quota from cgroup v2 `cpu.max` (or v1 CFS pair) and exports `MAGIC_CONTEXT_INTRA_OP_THREADS`; P3 fetch-time patch sets `session_options.intraOpNumThreads` from it when the caller did not. Test binds a fake `cpu.max` (`200000 100000`) and asserts `THREADS=2` plus presence of the P3 marker. |
| D7 | Low | **Fixed** | `core/opencode_image_test.sh` (new), `core/BUILD.bazel` | New `//core:opencode_image_test` composes `opencode_rootfs` + the four magic-context tars and runs `--version` and an ORT session under `bwrap`. Tagged `local`/`no-sandbox`, gated `linux/aarch64`. Passes. |
| D8 | Low | **Fixed** | `third_party/licenses/` (new), `third_party/BUILD.bazel`, `core/BUILD.bazel` | Added aggregated `LGPL-2.1-or-later`, `GPL-3.0-or-later`, `GCC-exception-3.1`, `MIT`, `Apache-2.0` texts + index README; installed at `/THIRD_PARTY_LICENSES/`. README flags the model **has no upstream LICENSE file** and needs legal review. `third_party/licenses` is skipped by the pin verifier (not a fetched dependency). |
| D9 | Low | Accept | — | Unchanged (full npm tarball fetch accepted). |
| D10 | Low | Accept | — | Unchanged; new smoke test now mounts `/sys` for the ORT path where it matters. |
| D11 | Low | Accept | — | `$schema` is an editor hint only; not fetched. |
| D12 | Low | **Fixed** | `core/BUILD.bazel` | Added `XDG_CONFIG_HOME=/root/.config` to the image env so config discovery does not depend on `HOME`. |
| D13 | Med | Fixed (pre-existing) | — | `librt`/`libresolv`/NSS + `nsswitch.conf` were already mapped; re-verified by the new image test. |
| D14 | Low | Accept | — | Debian bookworm glibc 2.36 satisfies current OpenCode/ORT symbol needs. |
| D15 | Low | Open | — | ORT `1.30.0` still matches the plugin's optional dependency; re-check on plugin bumps. |

## D1 rationale (why deferred, not forced)

D1 asks to replace the committed `artifact.tar.gz` with an in-repo Bun rebuild
from the npm tarball + pinned runtime packages. I verified that this is **not
reproducible from the npm tarball alone**:

1. The npm tarball (`@cortexkit/opencode-magic-context@0.49.125`, sha
   `f248b098…ebc7`) contains only `dist/`, `src/` (partial), `index.js`,
   `tui.js`, `package.json`, `README.md`. It has **no build scripts** and **no
   `src/index.ts` / worker entry points** that the published build command
   needs (`bun ../../scripts/clean-dist-chunks.mjs`, `scripts/build-tui.ts`,
   `scripts/build-transformers-node-wasm.ts`, `src/index.ts`, …).
2. The committed artifact is **not** the npm `dist/`. npm `dist` is 32 MB / 151
   files and leaves imports of `zod`, `onnxruntime-web`, `sharp`, etc.
   external. The artifact is 13 MB / 135 files, content-hashes its chunks
   differently, inlines the pure-JS closure, and even embeds `package.json`.
   Re-bundling the npm `dist` would produce a *different* bundle whose
   behavior is unvalidated.
3. `ctx.extract` / Starlark cannot run the upstream bundler, and a faithful
   rebuild requires an upstream **source snapshot at the release tag plus its
   lockfile and dev dependencies**, then `bun install` (network). That is a new
   supply-chain surface, not a safe automated change.

Recommendation: either keep the hash pin (status quo, integrity-checked), or
vendor the full upstream repo at the release tag (scripts + lockfile) and add a
`third_party/bun` (glibc exec toolchain, Bun 1.4.4) + `bun_build` rule against
that snapshot in a dedicated change. Until then the plugin is reproducible by
hash, not by build.

## Remaining / newly-discovered defects

| ID | Severity | Status | Rationale / repro |
| --- | --- | --- | --- |
| D1 | High | Deferred | See rationale above. Repro: `tar tzf /tmp/mctx.tgz` shows no `src/index.ts`/`scripts/`; compare `dist` sizes/imports against `third_party/opencode-magic-context/artifact.tar.gz`. |
| D15 | Low | Open | `onnxruntime-node` is pinned 1.30.0 while the plugin declares it optional with a semver range. Re-check on every plugin bump. |
| D9/D10/D11/D14 | Low | Accepted | Unchanged documented tradeoffs. |

### New issues introduced or observed this pass

| ID | Severity | Description / repro |
| --- | --- | --- |
| N1 | Low | The `/data` model symlink is only created when `access(path, F_OK) != 0`; a *dangling* pre-existing symlink makes `access` fail and `symlink()` return `EEXIST`, so it is not repaired. Real fresh volumes are unaffected. Fix if needed by `lstat` + `unlink` before `symlink`. Repro: pre-create a dangling `/data/models/Xenova/all-MiniLM-L6-v2`, boot the image, observe it is left dangling. |
| N2 | Low | The P3 thread-cap patch assumes `process.env` exists in the Node transformers chunk. That chunk is Node/Bun-only, so this is safe today, but a future browser build must not reuse the patch. Repro: grep the patch marker in `dist/transformers.node-*.js`; it is not applied to `transformers-web.js`. |
| N3 | Low | D7 requires host `bwrap` and user namespaces; it is gated to linux/aarch64 and tagged `local`/`no-sandbox`, but a host without `bwrap` cannot run it locally. The test fails with an explicit "bwrap not found" message. |

## Assumptions / risks / follow-ups

- The plugin's pooling preflight is short-circuited by the seeded
  `resolution.json` (`status:"ready"`), so no Hugging Face `resolve/main` call
  occurs on first use. The `/data` symlink is additive and points at the
  read-only bundled weights; cache writes still go to `/data/models/source/...`.
- P3 changes the fetched plugin at unpack time (same mechanism as P1/P2). The
  artifact hash in `pin.json` is unchanged; the extension fails loudly if the
  patch anchor ever stops matching (it requires exactly one occurrence).
- License texts were retrieved from `spdx/license-list-data`; the model's
  Apache-2.0 status rests on the model card, not an upstream LICENSE file —
  flagged for legal review in `third_party/licenses/README.md`.
- Full OpenCode session execution (provider credentials), a real mounted
  `/data` volume, and non-root runtime were not exercised; D5 documents the
  root/volume contract instead of changing it.
