# Self-contained `opencode-magic-context` — research, PoC, and feasibility

Date: 2026-12-07
Scope: research + `/tmp` experiments only. No repo build files were modified.
Pinned base: `@cortexkit/opencode-magic-context@0.49.125`, npm tarball sha256
`f248b0987a00facbb3eff5726f82a122333727b5e917dc603ae48bf80837ebc7`
(upstream `cortexkit/magic-context` tag `v0.49.125`, MIT).

Companion files:
`DEPENDENCY_MATRIX.md`, `BUILD_RECIPE.md`, `DEFECTS.md`.

## 1. Verdict (short)

**Partially feasible.**

- **Feasible and proven:** a *self-contained directory artifact* with **all
  pure-JS dependencies that can be inlined baked into the `dist` bundle**, plus
  a trimmed `onnxruntime-web` WASM runtime and a trimmed `ai-tokenizer` package
  (the latter is runtime-`require`d), and **no `npm install` required at
  runtime**. It loads under both Node 24.21.0 and Bun 1.4.4; a real embedding
  worker produced 384-dim vectors from `Xenova/all-MiniLM-L6-v2` using only the
  bundled WASM runtime. Core (no embeddings) **loads with zero `node_modules`**
  (token counts then fall back to a heuristic unless `ai-tokenizer` is present).
- **Not feasible:** a literal **single `.js` file with no sidecars**. The plugin
  spawns worker entry files by relative URL, and `onnxruntime-web` resolves its
  package path and `.wasm` assets at runtime.
- **Not fully offline:** local embeddings still download a ~91 MB model from
  Hugging Face on first use unless the cache/model is pre-seeded.
- **Full native parity** is possible but platform-specific (`onnxruntime-node`
  + `sharp`), so it is not a single portable artifact.

**Recommended strategy: S4 (hybrid)** — pre-build a pinned tarball with
`bun build` multi-entry + splitting (inline private/pure JS, keep
`onnxruntime-web` external), then vendor a trimmed `onnxruntime-web` subtree and
a trimmed `ai-tokenizer`, with two documented one-line patches to the published
`dist`.

**Minimal achievable target:** `core + embeddings (WASM-only)`, including exact
tokenizer. Measured artifact: **38,041,036 B unpacked, 9,441,570 B `.tar.gz`,
956 files, sha256 `50dcc2f6e871219f8996b0b4ad641f6dfb4f9a11991e280a5ef0276e2d569553`**.

## 2. What was actually verified

Environment: node `v24.21.0`, bun `1.4.4`, npm `12.2.0`, linux/arm64, network
available. Base tarball sha256 re-computed and matched.

Scan of the published `dist` (262 `.js`):

- Only these external specifiers survive: `@opencode-ai/plugin`,
  `onnxruntime-web/webgpu`, `sharp`, `onnxruntime-node` (via
  `requireFromHere`), `bun:ffi`, `bun:sqlite`, `node:sqlite`, and `node:*`.
- Everything else (`zod`, `ai-tokenizer`, `quickjs`, `subc`, `sdk`,
  `comment-json`, `jsonc-parser`, `@jitl/quickjs-*`) is already physically
  bundled into `dist` chunks. This is the key reason a re-bundle is tractable:
  the remaining surface is small and explicit.

The plugin's own build script confirms the intended externals:

```text
--external @opencode-ai/plugin --external onnxruntime-node --external
onnxruntime-web --external sharp --external bun:ffi --external bun:sqlite
--external node:sqlite
```

## 3. What "all required dependencies included in dist JS" can mean

| Tier | Definition | Result |
| --- | --- | --- |
| (a) core only | Plugin loads and context management works; embeddings not initialized | **Achievable** with `dist/` re-bundle + `src/` + `package.json`; zero `node_modules`. Loads under Node and Bun. Token counts fall back to heuristic unless `ai-tokenizer` is shipped (see D10), so "core with exact tokenizer" needs 4.7 MB extra. |
| (b) core + embeddings | Local embeddings via WASM | **Achievable and tested.** Re-bundle + trimmed `onnxruntime-web` (14 MB) + trimmed `ai-tokenizer` (4.7 MB) + two patches. Worker returned `loaded=true`, 2×384-dim vectors under both Node and Bun. |
| (c) full parity | native ONNX + sharp image path + WASM fallback + TUI | **Achievable but not portable.** Add `onnxruntime-node` linux/arm64 (~25 MB) and `sharp` + libvips arm64 (~18.5 MB). Platform-specific; not tested end-to-end in this task (see D06). TUI remains host-provided. |

### 3.1 Can `onnxruntime-web` be bundled (JS + wasm)?

Its **JS** can be bundled, but the plugin does not use it that way. In
`dist/index-5j3spfvd.js:1248-1325` the plugin:

1. `createRequire(import.meta.url).resolve("onnxruntime-web")`
2. `import(import.meta.resolve("onnxruntime-web"))`
3. sets `ortWeb.env.wasm.wasmPaths = <dirname(entryPath)>/`
4. stores it on `globalThis[Symbol.for("onnxruntime")]`

Bundling `onnxruntime-web` into `index.js` makes step 1 fail when no package
exists on disk, so `injectWasmOrt()` returns false and local embeddings are
disabled. Therefore **onnxruntime-web must remain an on-disk package** (or the
plugin must be patched). Its `.wasm` is inherently a sidecar asset.

Trimmed keep-set that actually works (tested):

```text
node_modules/onnxruntime-web/package.json
node_modules/onnxruntime-web/dist/ort.node.min.js         # require.resolve target
node_modules/onnxruntime-web/dist/ort.node.min.mjs        # import.meta.resolve target
node_modules/onnxruntime-web/dist/ort.webgpu.bundle.min.mjs
node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.mjs
node_modules/onnxruntime-web/dist/ort-wasm-simd-threaded.wasm   # 13 MB
```

The 23 MB `ort-wasm-simd-threaded.asyncify.wasm` referenced by the WebGPU bundle
is **not needed** in the injected-global path; removing it still produced
embeddings (D17). `ort.node.min.mjs` imports `onnxruntime-common`, which is
shipped nested as in the npm layout.

### 3.2 Can `sharp` / `onnxruntime-node` be avoided?

Yes, for WASM-only. Both are only needed by `transformers.node-...js`, which is
lazily imported. Dropping them makes the native attempt fail; the plugin then
falls back to WASM — **but only after patch P2** (below), because the ESM error
`Cannot find package 'sharp'` is not in the plugin's "native runtime missing"
list (`dist/index-5j3spfvd.js:1475`).

### 3.3 Runtime switches

The plugin does have switches (`dist/index-r3f85n7y.js:6900`, `:6958-6984`):

```text
embedding.provider: "local" | "openai-compatible" | "off"   (default "local")
embedding.local_runtime: "auto" | "native" | "wasm"         (default "auto")
```

`provider: "off"` makes the plugin core-only with no ONNX load. However,
`local_runtime: "wasm"` alone is **not** sufficient with an unpatched published
`dist`: `transformers-node-wasm.js` unconditionally requires
`onnxruntime-node` at module scope, so the "wasm" file still fails if that
package is absent. Patch P1 is required for a genuinely native-free artifact.

## 4. PoC: exact things tried and results

### 4.1 Install and scan

- `npm install --omit=dev --legacy-peer-deps`: 82 packages, 563 MB
  `node_modules` (includes `onnxruntime-node` 288 MB, `onnxruntime-web` 130 MB,
  `@opencode-ai` 55 MB, `ai-tokenizer` 31 MB, `@img` 19 MB).
- `npm ci --omit=dev --omit=optional --legacy-peer-deps` with the generated
  lockfile: 56 packages, 254 MB, no `onnxruntime-node`/`sharp`.

### 4.2 S1 — re-bundle everything with no externals

`bun build dist/index.js --target node --format esm` (single entry):

- With `sharp` absent: **fails** `error: Could not resolve: "sharp"` at
  `dist/transformers.node-3zqr6k1w.js:768`.
- With `sharp`/`onnxruntime-node` external: **succeeds** (10.64 MB) but a
  single-entry bundle **hoists `import sharp` to the top level**, so importing
  the bundle without `sharp` fails immediately:
  `ERR Cannot find package 'sharp' imported from .../index.js`.
- With all deps installed and inlined: 10.9 MB index loads, but
  `createRequire().resolve("onnxruntime-web")` fails inside the bundle, so WASM
  embeddings cannot initialize; WASM assets are also absent.

**S1 verdict: not viable for embeddings; not viable as a core artifact without
`sharp` because of hoisting.**

### 4.3 S4 — multi-entry re-bundle, onnx external (recommended)

Command actually used (after patches):

```bash
bun build dist/index.js dist/embedding-worker.js dist/embedding-worker-process.js \
  dist/migration-worker.js dist/auto-search-worker.js dist/raw-ordinal-warmup-worker.js \
  dist/compaction-marker-candidates-worker.js dist/chunk-embedding-write-worker.js \
  --outdir <artifact>/dist --target node --format esm --splitting \
  --entry-naming '[name].[ext]' \
  --external onnxruntime-web --external onnxruntime-node --external sharp
```

Result: 135 files, ~13 MB; worker entry names preserved; relative worker URLs
(`new URL("./embedding-worker.js", import.meta.url)`) resolve. The lazily
imported `transformers.node-...js` becomes a separate chunk, so its
`import sharp` does **not** poison core startup.

Two source patches applied to the extracted published `dist` before building:

```diff
--- dist/transformers-node-wasm.js
+++ dist/transformers-node-wasm.js
@@
-var onnx_node_default = requireFromHere("onnxruntime-node");
+var onnx_node_default; try { onnx_node_default = requireFromHere("onnxruntime-node"); } catch {}
```

```diff
--- dist/index-5j3spfvd.js
+++ dist/index-5j3spfvd.js
@@
-  if (lower.includes('could not load the "sharp" module'))
+  if (lower.includes('could not load the "sharp" module') ||
+      lower.includes("cannot find package 'sharp'") ||
+      lower.includes('cannot find package "sharp"'))
     return true;
```

After the build, `dist/transformers-web.js` and the patched
`dist/transformers-node-wasm.js` are copied next to the bundle (they are loaded
by variable URL, so `bun build` does not emit them).

### 4.4 Verification results

- `node -e "import('<artifact>/dist/index.js')"` → `LOADED`, default export id
  `opencode-magic-context`; default keys `id, server, setup`.
- Same import with `node_modules` renamed away → **core loads with zero
  `node_modules`**.
- `bun -e "await import('<artifact>/dist/index.js')"` → loaded.
- Worker smoke test (`embedding-worker.js`, `runtimePreference: "auto"`, no
  `onnxruntime-node`, no `sharp`):

```text
ARTIFACT2 WORKER {"loaded":true,"vectors":2,"dim":384,"failure":null}
runtime: wasm, model: Xenova/all-MiniLM-L6-v2
```

  Both Node 24 and Bun 1.4.4 passed. This exercises the native-failure →
  WASM-fallback path (P2) and the WASM pipeline.
- Exact tokenizer test via `createRequire(dist/index.js)`:
  `require.resolve("ai-tokenizer")` and `require.resolve("ai-tokenizer/encoding/claude")`
  succeed; `new Tokenizer(claudeEncoding).encode("hello world")` → 2.
- Model cache after first run: 91,100,283 B
  (`onnx/model.onnx` 90,387,606 B; tokenizer 711,661 B).

### 4.5 Artifact measurement

| Metric | Value |
| --- | --- |
| Unpacked artifact | 38,041,036 B |
| `.tar.gz` (gzip -9n, normalized) | 9,441,570 B |
| Files | 956 |
| SHA-256 | `50dcc2f6e871219f8996b0b4ad641f6dfb4f9a11991e280a5ef0276e2d569553` |
| `dist/` | ~13 MB, 135 files |
| `node_modules/` | ~23 MB (`onnxruntime-web` 14 MB, `ai-tokenizer` 4.7 MB, protobufjs etc.) |
| `src/` (TUI/shared) | 3.8 MB |

The tarball is deterministic under the recorded command (`--sort=name`,
`--mtime=@0`, `--owner=0`, `--group=0`, `gzip -9n`), but the **bundle bytes are
not guaranteed across bun versions** (D13).

## 5. Strategy comparison

| Strategy | What it is | Outcome | Verdict |
| --- | --- | --- | --- |
| **S1** re-bundle published `dist`, force all externals inline | single-entry `bun build` | Fails on missing `sharp`; single-entry hoists `import sharp`; onnx runtime still needs package + wasm; embeddings impossible | **No** |
| **S2** `bun/npm install` prod deps, vendor `node_modules` | keep published `dist`, ship 254–563 MB `node_modules` | Works, simplest, but not "in dist JS", huge, includes native/platform deps if optional not omitted | **Fallback only** |
| **S3** rebuild from upstream monorepo source | full Bun workspace, no externals | Needs `packages/plugin`, `retina-local-fs`, dev deps, Bun 1.4.2+, and source changes to stop the intentional externals; not hermetic; no advantage over S4 | **No** |
| **S4** hybrid: inline pure JS, keep `onnxruntime-web` + wasm assets, drop native paths, 2 patches | multi-entry `bun build` + trimmed onnx/tokenizer | **Validated end-to-end**; 38 MB unpacked / 9.4 MB tar; core works with no `node_modules`; WASM embeddings work under Node + Bun | **Recommended** |
| **S5** upstream single-file/`--compile`/release asset | check upstream | GitHub release `v0.49.125` has **0 assets**; no `--compile` or single-file artifact in repo/README; npm tarball is the only prebuilt artifact | **Does not exist** |

## 6. Recommended approach

**S4, prebuilt and pinned.** Produce a self-contained tarball (recipe in
`BUILD_RECIPE.md`) and pin it under `third_party/opencode-magic-context/` using
the existing `source_only` + `strip_prefix` archive convention, with the
generated external `BUILD.bazel` exposing a public `filegroup`.

Why prebuilt, not built by Bazel: `MODULE.bazel` has no Node/Bun toolchain, and
the build needs the npm registry and semver resolution. Adding a Hermetic
Node/Bun toolchain would not make this hermetic (registry access, lockfile
provenance, large downloaded toolchain) and is not justified. Pin the artifact
bytes and verify sha256.

Bazel target semantics: `//third_party/opencode-magic-context:plugin` is a
**staging bundle**, not something Bazel executes. OpenCode loads it at runtime
from a directory (`~/.config/opencode/plugins/opencode-magic-context/` or its
package manager). The artifact is deliberately a directory with
`package.json`, `dist/`, `src/`, and `node_modules/`.

## 7. Effort, risk, licensing, security

**Effort**

- Build script + patches + artifact assembly: 4–6 h.
- Bazel package, extension, verifier pass: 2–4 h.
- Runtime smoke against pinned OpenCode 2.4.5 + config matrix
  (`local`/`off`/`openai-compatible`, Node and Bun): 4–8 h.
- Licensing/NOTICE and provenance: 2 h.
- **Initial total: 2–3 engineer-days.**
- **Per version bump: 3–6 h** (re-lock, re-patch, re-bundle, re-test, re-pin),
  plus breakage risk if upstream changes the chunk layout or fixes/renames the
  patched lines.

**Residual risk (high)**

- Two source patches against generated `dist` chunks; line/pattern drift on
  every bump. No upstream guarantee.
- `bun build` output is not bit-reproducible across Bun versions; pin Bun 1.4.4
  and the artifact hash, and archive the exact tarball.
- npm semver ranges mean the lockfile is mandatory; without it, resolved
  versions already drift (`zod 4.6.7` vs declared `4.6.6`, `ai-tokenizer 1.0.7`,
  `@opencode-ai/plugin 1.19.6`).
- Local embeddings still need a 91 MB model download (and HF network) on first
  use; no offline guarantee unless the model is pre-seeded.
- OpenCode may re-resolve/install dependencies for a directory plugin; the
  vendored `node_modules` must be verified with the real host (D14).
- The PoC bundle inlines `@opencode-ai/plugin` 1.19.6 instead of relying on the
  host-provided peer. It is pure JS and loads, but the host's `tool()` helper
  identity/behavior should be checked against the pinned OpenCode 2.4.5; keeping
  `@opencode-ai/plugin` external is a viable alternative if identity matters.

**Licensing**

- Plugin MIT; most bundled deps MIT.
- `flatbuffers` and `long` Apache-2.0; `protobufjs`/`@protobufjs` BSD-3-Clause;
  `guid-typescript` ISC; `sharp` Apache-2.0 (if native parity).
- `onnxruntime-web` is MIT but its npm package does not ship a LICENSE file;
  the artifact should carry `THIRD_PARTY_LICENSES/onnxruntime-LICENSE`.
- Model (`Xenova/all-MiniLM-L6-v2`) is not included; model card is Apache-2.0
  (verify at the exact revision if you redistribute a cache).

**Security**

- Re-bundling changes the integrity surface from ~56 npm tarballs (with npm
  provenance/attestations that Bazel does not check) to one artifact whose
  sha256 Bazel checks. That is simpler but opaque: the pin no longer maps to
  auditable per-package digests.
- Record the base tarball hash, lockfile hash, tool versions, patch text, and
  build commands in `NOTICE`/`README` and mirror the artifact.
- Do not run the artifact through a package manager at build time.

## 8. Exact next steps

1. Create a small build-provenance directory (e.g. under
   `third_party/opencode-magic-context/build/` or a separate artifacts repo)
   containing the lockfile, patch files, and the build script from
   `BUILD_RECIPE.md`; publish the resulting tarball to controlled storage.
2. Verify the artifact (`node`/`bun` import, tokenizer, worker smoke) and record
   its sha256.
3. Add `third_party/opencode-magic-context/` with `pin.json`, the validated
   module extension, `BUILD.bazel`, `README.md`, `LICENSE`, `NOTICE`.
4. Wire `MODULE.bazel` with the `use_extension`/`archive`/`use_repo` triple.
5. Run `bazel build //third_party/opencode-magic-context:plugin`,
   `bazel test //third_party:verify_opencode_magic_context`, then
   `./tools/verify.sh`.
6. Run an OpenCode 2.4.5 startup smoke with the artifact installed as a
   directory plugin, both with `embedding.provider: "off"` and with local
   embeddings (pre-seeded model cache) under Node and Bun.
7. Decide whether to pre-seed the model cache (adds ~91 MB) or document the
   first-run download.
