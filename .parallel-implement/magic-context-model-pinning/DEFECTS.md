# Defects and risks — model pinning/bundling + `/data` storage routing

Status vocabulary: **Open** (unaddressed), **Mitigated** (design contains it),
**Verified** (confirmed by a command/request), **Needs verification** (cannot be
confirmed from available code/docs; test in the deployed image), **Fixed**
(self-review correction already applied to the map/report).

Design facts referenced: commit `751bff37182d3f1213fa05d7196b954e230abad9`;
bundled set is q8-only = 23,685,047 B (fp32 not bundled); pooling dir prefix
`sha256("Xenova/all-MiniLM-L6-v2") = 6f1b7d47...1bdb`; `//core` edit sets
`env = {"MAGIC_CONTEXT_STORAGE_DIR": "/data"}` on `opencode_image`.

| ID | Severity | Category | Description | Evidence | Remediation | Status |
| --- | --- | --- | --- | --- | --- | --- |
| D1 | **Critical** | Pinning | Build-time pinning does not constrain runtime downloads. The plugin passes no `revision`, so transformers.js defaults to mutable `main`; a fallback fetch can return different bytes than the pinned commit. | Plugin `pipeline(..., {dtype})` only (`dist/index-5j3spfvd.js:1635-1637`); default `revision="main"` (`dist/transformers.node-3zqr6k1w.js:28539`, `:864`). | Ship a complete bundle; block egress; or patch the plugin to pass `revision`; set `env.allowRemoteModels=false` for hard pinning. | Open |
| D2 | **High** | Offline | Local weights do not stop the pooling-metadata preflight from fetching `modules.json`/`config.json` via `resolve/main` on first use; offline it can stall ~20s then fall back. | `dist/index-5j3spfvd.js:335-340` (`resolve/main` URLs), `:466-505` preflight, `:497` `AbortSignal.timeout(20000)`. | Pre-seed `/data/models/.pooling-metadata/<sha256(model)>/resolution.json` (mean+normalize) on first boot. | Mitigated by seed (see D4) |
| D3 | **High** | Offline | `env.allowRemoteModels` stays `true`; a missing/corrupt file or a dtype mismatch silently triggers a download from `main`. | Default `allowRemoteModels: true` (`dist/transformers.node-3zqr6k1w.js:862`); plugin sets only `remoteHost`/`logLevel`/`cacheDir` (`dist/index-5j3spfvd.js:1618-1622`). | Complete bundle + CI smoke test with fetch blocked; or a small plugin patch to honor an offline flag. | Open / Needs verification |
| D4 | **High** | Runtime | A writable volume mounted at `/data` masks image-layer content under `/data`, so a baked symlink `/data/models/...` and the pooling `resolution.json` disappear, restoring the HF preflight. The model weights themselves are safe because they live under `<PLUGIN_ROOT>/models`, not `/data`. | OCI volume semantics; plugin storage root == model cache root (`dist/index-5j3spfvd.js:1618-1622`). | Init/entrypoint recreates the `models` symlink and 250-byte `resolution.json` under `/data` on first boot, or populate the volume out of band. | Needs verification |
| D5 | **High** | Runtime | `env=MAGIC_CONTEXT_STORAGE_DIR=/data` only routes the path; it does not create or `chmod` `/data`. If the volume is absent, root-owned, or read-only for the runtime user, SQLite/locks/`.pooling-metadata` fail. | Plugin calls `ensureStorageDirectorySync` and writes `.load.lock` under the storage dir (`dist/index-5j3spfvd.js:1607-1624`). | Mount `/data` writable, owned by the runtime user; smoke-test as that user. | Needs verification |
| D6 | **High** | Packaging | The bundle is q8-only, but the plugin default dtype is fp32. Without `embedding.local_dtype: q8`, transformers.js looks for `onnx/model.onnx`; with `allowRemoteModels=true` it downloads fp32. | dtype→suffix map (`dist/transformers.node-3zqr6k1w.js:13439-13451`); config schema `local_dtype` (`src/config/schema/magic-context.ts:825-843`); `DEFAULT_LOCAL_DTYPE="fp32"`. | Pin `embedding.local_dtype: q8` in the plugin config and add a CI check that the bundled filename matches the configured dtype. | Mitigated by config pin |
| D7 | **Medium** | Packaging | `pkg_tar(srcs = ["@repo//:filegroup"])` flattens external-repo files to basenames; the `onnx/` subdirectory is lost and the file lands at the wrong path. | Prototype: `srcs` produced `.../model_quantized.onnx` without `onnx/`; explicit `files = {label: dest}` produced the exact path. | Use the explicit `files` mapping shown in the map; add a test asserting `tar -tf` contains `.../onnx/model_quantized.onnx`. | Mitigated by explicit map |
| D8 | **Medium** | Licensing | The model card declares Apache-2.0 but neither the model repo nor the base repo ships a `LICENSE` file; redistribution lacks an upstream license text. | `cardData.license="apache-2.0"`; no LICENSE sibling; `sentence-transformers/.../resolve/main/LICENSE` → 404. | Bundle the Apache-2.0 text + a `NOTICE` (model id, commit, URLs, base model, per-file SHA-256); obtain legal review. | Open |
| D9 | **Medium** | Config / Image | The env var is set only on `opencode_image` (`harness/opencode`). If the plugin actually runs in a different image (e.g. `harness_image`), the routing is inert. The repo does not vendor the plugin, so placement is inferred. | `core/BUILD.bazel` `opencode_image` patch; no in-repo magic-context/plugin manifest. | Confirm the host image in the deployed environment; add the env var to `harness_image` too only if evidence shows the plugin runs there. | Needs verification |
| D10 | **Low** | Reproducibility | HF's tree API exposes only a Git blob SHA-1 for plain files, not a content SHA-256; using `oid` as a content hash would be wrong. | Tree API: `config.json` has `oid` only; ONNX has `lfs.oid` (SHA-256). | Record computed SHA-256 for plain files in `pin.json` and verify each after download. | Mitigated by manifest |
| D11 | **Low** | Bazel | The model alias tagged `manual` is skipped by `bazel build //...`, so the wildcard verify does not exercise the ~23.7 MB fetch. | Repo convention `bazel build //...` (`AGENTS.md`); alias `tags=["manual"]`. | Add an explicit `bazel build //third_party/magic-context-model:model` (or the image target) to CI. | Open |
| D12 | **Low** | Packaging | `q8` and `int8` are byte-identical at this commit; treating them as separate artifacts wastes space/confuses the dtype check. | Both 22,972,370 B, LFS SHA-256 `afdb6f…`. | Bundle one quantized file selected by the configured dtype; document the alias. | Verified |
| D13 | **Low** | Security | `HF_ENDPOINT` overrides `env.remoteHost` for both transformers.js and the pooling preflight, so a poisoned value redirects fetches to an arbitrary host. | `dist/index-5j3spfvd.js:1158-1165`, pooling `remoteHost()` `:328-331`. | Do not set `HF_ENDPOINT` in the image, or allowlist/pin it. | Needs verification |
| D14 | **Low** | Docs | The image env routes a path but does not declare `/data` as an OCI `volume`; operators may forget to mount it, leaving writes in the container's ephemeral layer. | `oci_image` has a `volumes` attribute (`oci/defs.bzl`), unused here. | Document the expected `/data` mount in deploy; optionally add `volumes=["/data"]` (not required, kept minimal per task). | Open |
| D15 | **Medium** | Compatibility | Switching to a q8-only bundle changes the embedding model identity; any vectors previously produced with fp32 are a different space and must be re-embedded. | Plugin folds dtype/model into the embedding identity (`src/config/schema/magic-context.ts` `local_dtype` docs: switching dtype re-embeds). | Ship q8 from the start, or run a re-embed/backfill on upgrade; do not mix fp32 and q8 vectors. | Accepted |
| SM1 | **Low** | Self-review (map) | First map draft placed vertical arrows one column right of the geometric box center (used `width//2`). | Local verifier reported arrow col 31 vs center 30. | Use `(width-1)//2`; now arrows at 30 (left) and 83 (right). | Fixed |
| SM2 | **Low** | Self-review (map) | First draft drew the `/data`↔runtime edge pointing into `/data`, inverting the dependency, and labelled it `uses`. | Draft review. | Edge now `◀┄┄store┄` pointing to the runtime, labelled `store`. | Fixed |
| SM3 | **Low** | Self-review (map) | First draft `env` box contained a stray trailing `}` after `"/data" }`. | Draft review. | Removed; box now shows `"/data"` then a single closing `}`. | Fixed |

## Top 3 defects

1. **D1/D3 — runtime is not actually pinned or offline.** No `revision` (default
   `main`) and `allowRemoteModels=true` mean a complete bundle avoids downloads
   only in the happy path. Hard guarantee needs egress blocking or a small patch.
2. **D4/D5 — volume masking and writability of `/data`.** The env var routes the
   path but a `/data` volume can hide the optional pooling seed, and a
   non-writable `/data` breaks SQLite and the load lock. Weights are unaffected
   because they live under `<PLUGIN_ROOT>`.
3. **D2 — pooling preflight.** Even fully local weights trigger an HF metadata
   request on first use unless `/data/models/.pooling-metadata/.../resolution.json`
   is pre-seeded (on the volume).
