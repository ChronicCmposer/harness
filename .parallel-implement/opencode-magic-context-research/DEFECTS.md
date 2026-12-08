# Defect log: `opencode-magic-context` third_party integration (revised)

Revised 2026-12-07 for the **self-contained rebuild** design: Bun re-bundles the
published `dist` (pure-JS deps inlined) and the non-JS runtime closure is vendored
into the same pinned artifact. This supersedes the earlier "pin the npm tarball
only" design. Base: `@cortexkit/opencode-magic-context@0.49.125`, npm tarball
sha256 `f248b098...ebc7`.

Severity counts are listed at the bottom. "Needs verification" marks unprobed claims.

| ID | Severity | Category | Description | Evidence | Remediation | Status |
| --- | --- | --- | --- | --- | --- | --- |
| D01 | Critical | Supply-chain | Base npm tarball alone is not self-contained (no `node_modules`; 10 direct + optional native deps). Under the revised design this is fixed by rebuilding and vendoring, not by the base pin alone. | Registry metadata + tarball listing; `magic-context-selfcontained/REPORT.md` | Rebuild with Bun and vendor the remainder (§4); never ship the bare tarball as runnable. | Resolved by rebuild |
| D02 | High | Design / Runtime | Bazel only builds the artifact; OpenCode loads it at runtime, so determinism depends on the consumer using the built filegroup rather than an updater-managed install. | opencode plugin docs; upstream README update semantics | Provide only the `:plugin` filegroup; staging/install/auto-update are out of scope. | Accepted (out of scope) |
| D03 | High | Upstream | No GitHub release asset (`assets: []`); the npm tarball is the only runnable base, and it must be re-bundled. | `api.github.com/repos/cortexkit/magic-context/releases/latest` | Pin the npm tarball as the rebuild input; record that sources require the monorepo build. | Open |
| D04 | High | Repo-convention / Testability | Verifier has no first-class concept of a runtime asset, a `bun_build` rule, or a Bun toolchain; generated-BUILD checks only know `native_binary`/`go_library`. | `third_party/verifier.go:608-640`, `:163-171`, `:438-485` | Extend the verifier/convention (artifact kind + toolchain/rule checks) or document an explicit override. | Open |
| D05 | High | Security / Supply-chain | Upstream publishes SHA-512/SHA-1 + attestations but no SHA-256; the base sha256 is trust-on-first-use and the extension does not check npm signatures. | Registry `dist` block; computed `f248b098...` | Record derivation in NOTICE; cross-check sha512/shasum on bumps; optionally verify attestations. | Open |
| D06 | High | Testability | No automated proof the rebuilt plugin loads/initializes. Verification only checks pin/build shape. | `third_party/verify.bzl:24-62`; `tools/verify.sh:7-8` | Add a Node/Bun import + embedding-worker smoke (and an OpenCode 2.4.5 startup probe) outside the hermetic test. | Mitigated (smoke defined) |
| D07 | Medium | License | Base tarball has no `LICENSE`/`NOTICE`; the rebuild also bundles third-party code, so an inventory is required. | Tarball top level; repo tag `LICENSE` 200, `NOTICE` 404 | Commit plugin `LICENSE`/`NOTICE` plus `THIRD_PARTY_LICENSES/`. | Mitigated in design |
| D08 | Medium | Design / Docs | The artifact remains multi-file ESM (bundled chunks + WASM + workers), not a single `.ts` drop-in. | Tarball/`dist` layout; worker `new URL(...)` | Document the directory shape; never advertise single-file install. | Accepted |
| D09 | Medium | Supply-chain | npm versions can be unpublished; the revised design pins more tarballs, so there are more availability surfaces. | npm policy; runtime-package pins | Mirror verified tarballs in controlled storage; sha256 remains identity. | Open |
| D10 | Medium | Repo-convention | `pin.json` has no `kind`/install-path/target field; `source_only` conflates "compile from source" with "not a single binary", now also covering a rebuild input. | `third_party/template/pin.json`; `jq`/`opencode` pins | Add `kind`, `target`, `install_prefix`, `license` before more runtime assets land. | Open |
| D11 | Medium | Design | Runtime compatibility with the repo's opencode 2.4.5 is unprobed. **Needs verification.** | Plugin peerDependencies; `third_party/opencode/pin.json:4` | Run a startup smoke on the pinned image; record result. | Needs verification |
| D12 | Medium | Docs / Repo-convention | No repo guidance covers runtime-only third_party assets or Bun-rebuilt artifacts. | `third_party/README.md`; `AGENTS.md` | Add a "runtime assets / rebuilt artifacts" section. | Open |
| D13 | Low | Repo-convention | `verify.bzl` derives the extension filename from the directory basename. | `third_party/verify.bzl:29-41` | Name it exactly `opencode-magic-context-module-extension.bzl`. | Open |
| D14 | Low | Repo-convention | Platform-gating convention exists only for executables; no pattern for platform-free assets. | `third_party/opencode/BUILD.bazel:18-46`; `yq`/`jq` | Document that no `select()` is needed for host-independent assets. | Open |
| D15 | Low | Upstream | Extremely high release cadence (multiple 0.49.x/day); pins go stale fast. | npm `time` for 0.49.125 | Pin deliberately; bump on a schedule. | Open |
| D16 | Low | Docs / Upstream | Historian fails unless `historian.opencode.model` is a real provider/model-id. | Plugin README | Ship a `magic-context.jsonc` example. | Open |
| D17 | Low | Security | Broad runtime surface (SQLite, workers, local RPC) and re-bundling aggregates ~56 packages into one hash. **Needs verification.** | Upstream structure; PoC package count | Focused security review + provenance in NOTICE. | Open |
| D18 | Low | Testability | Upstream tests need Bun 1.4 + full workspace; not portable to this hermetic repo. | Root/package `package.json` | Run upstream tests in a separate CI lane. | Open |
| D19 | Low | Repo-convention | Template `pin.json` schema drift (`binary_sha256` without `binary`). | `third_party/template/pin.json` vs `opencode`/`yq` | Fix the template separately. | Open |
| D20 | Low | Docs / Upstream | Repo renamed `opencode-magic-context` -> `magic-context`; npm name unchanged. | Commit `3bf4d4b`; npm name | Keep `owner_repo: cortexkit/magic-context`, `name` = npm basename. | Open |
| D21 | High | Bundling / WASM | `onnxruntime-web` cannot be inlined: the plugin resolves it with `createRequire`/`import.meta.resolve` and sets `wasmPaths` from the package dir; its `.wasm` is a sidecar. | `dist/index-5j3spfvd.js:1248-1325`; PoC all-inline fails | Vendor a trimmed `onnxruntime-web` (JS + `ort-wasm-simd-threaded.wasm`) in the artifact. | Mitigated (vendored) |
| D22 | High | Bundling / Runtime | `ai-tokenizer` is runtime `createRequire`d; the inlined copy is dead code, and omitting the package silently degrades token counts to a heuristic. | `dist/index-jmy05xny.js:510-620` | Vendor a trimmed `ai-tokenizer` (+ `encoding/claude`) in the artifact. | Mitigated (vendored) |
| D23 | High | Reproducibility / Drift | P1/P2 patch generated `dist` patterns that change on every upstream bump; a missing pattern must fail the build, not silently skip. | `BUILD_RECIPE` §2; published `dist` chunk names | Record patches with provenance; assert patterns exist; re-audit each bump. | Open |
| D24 | High | Reproducibility | `bun build` output is not bit-stable across Bun versions; the 133-file/11 MB result is for 1.4.4 only. | PoC; hashed chunk names | Pin Bun 1.4.4; verify the produced artifact sha256; re-baseline on upgrades. | Open |
| D25 | Medium | Licensing | Bundled deps include Apache-2.0 (`flatbuffers`, `long`), BSD-3-Clause (`protobufjs`), ISC (`guid-typescript`), and MIT `onnxruntime-web` (ships no `LICENSE`). | Registry license fields; package listings | Add `THIRD_PARTY_LICENSES/` and a NOTICE inventory. | Mitigated in design |
| D26 | Medium | Size | Self-contained artifact is ~38 MB unpacked / ~9.4 MB `.tar.gz` (dist ~13 MB, vendor ~23 MB). | PoC measurement | Keep the trimmed keep-set; cache the external repos. | Accepted |
| D27 | Medium | Runtime / Network | ~91 MB embedding model still downloads from Hugging Face on first use; code self-containment is not offline operation. | PoC model cache 91,100,283 B | Document first-run download or pre-seed the cache (separate payload). | Accepted |
| D28 | Medium | Maintenance | Option A pins ~10 runtime tarballs; each is an upgrade/availability surface, versus one vendor tarball (option C). | Dependency matrix | Prefer a single pinned vendor tarball if churn outweighs hermeticity; otherwise lockfile + hashes. | Open |
| D29 | Low | Bundling | `@opencode-ai/plugin` is imported only by `dist/index.js`; whether to inline (49 KB) or keep host-provided is a contract choice. | entry import scan | Inline the pinned tarball for self-containment, or document the host-provided contract. | Open |
| D30 | Low | Repo-convention | `source_only` now doubles as "rebuild input", a further semantic stretch beyond "no single binary". | `third_party/verifier.go:142-300` | Introduce `kind` (e.g. `npm-rebuild`) rather than overloading `source_only`. | Open |

## Severity counts

| Severity | Count |
| --- | --- |
| Critical | 1 |
| High | 9 |
| Medium | 10 |
| Low | 10 |
| **Total** | **30** |
