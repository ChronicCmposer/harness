# Dependency matrix — `@cortexkit/opencode-magic-context@0.49.125`

Date: 2026-12-07. Base artifact: npm tarball sha256
`f248b0987a00facbb3eff5726f82a122333727b5e917dc603ae48bf80837ebc7`
(6,655,885 bytes; 31,155,525 bytes unpacked; `dist/` 262 `.js` + 788 `.d.ts`, ~32 MB).

Method: extracted the published tarball, scanned all 262 `dist/*.js` files for
static imports, dynamic `import()`, `require()`, `createRequire(...).resolve()`,
`import.meta.resolve()`, and `new URL(..., import.meta.url)`. Publisher sizes are
`dist.unpackedSize` from the npm registry (or measured when noted). "Bundled in
published dist?" means the code is physically present in `dist/`, not merely
declared in `package.json`.

## 1. Direct runtime dependencies (`packages/plugin/package.json`)

| Package / specifier | Version resolved in PoC | Bundled in published `dist`? | Can inline in JS? | Artifact type | Publisher unpacked size | License | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `@cortexkit/subc-client` | 0.11.1 | yes | yes | pure JS | 476,711 B | MIT | Fully inlined by `bun build`. |
| `@jitl/quickjs-singlefile-cjs-release-asyncify` | 0.32.0 | yes | yes | JS with embedded WASM data | 6,130,053 B | MIT | "singlefile" variant embeds its WASM; no sidecar. |
| `@opencode-ai/plugin` | `^1.17.11` → 1.19.6 | no (external) | yes | pure JS | 49,455 B | MIT | Host-provided peer; **inlining works** (artifact loaded without host). Keeping it external is also possible. |
| `@opencode-ai/sdk` | `^1.17.11` → 1.19.6 | yes | yes | pure JS | 777,647 B | MIT | Inlined. |
| `ai-tokenizer` | `^1.0.6` → 1.0.7 | yes | partial | pure JS but **runtime `require()`d** | 31,879,925 B | MIT | See D10: plugin calls `createRequire(...).resolve("ai-tokenizer")`; bundled copy is dead. Ship the package (trimmed 4.7 MB) or token counts degrade to heuristic. |
| `comment-json` | 5.0.0 | yes | yes | pure JS | 72,700 B | MIT | Inlined. |
| `jsonc-parser` | 3.3.1 | yes | yes | pure JS | 212,821 B | MIT | Inlined. |
| `onnxruntime-web` | 1.26.0-dev.20260416-b7804b056c | no (external) | **no (not fully)** | JS + `.wasm` sidecars | 133,894,613 B | MIT | `createRequire().resolve()` + `import.meta.resolve()` + `env.wasm.wasmPaths = dirname(entryPath)`. Must exist as an on-disk package (trimmed to 14 MB). |
| `quickjs-emscripten` | 0.32.0 | yes | yes | JS + embedded WASM data | 2,448,401 B | MIT | Inlined. |
| `zod` | `^4.6.6` → 4.6.7 | yes | yes | pure JS | 6,148,944 B | MIT | Inlined. |

## 2. Optional native dependencies

| Package / specifier | Version | Bundled in published `dist`? | Can inline in JS? | Artifact type | Publisher unpacked size | License | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `onnxruntime-node` | 1.30.0 | no (external) | **no** | native `.node` + `libonnxruntime.so` | 301,068,136 B | MIT | `requireFromHere("onnxruntime-node")` at top of `transformers-node-wasm.js`. Linux/arm64 subset is ~25 MB. Not portable. |
| `sharp` | `^0.35.0` → 0.35.6 | no (external) | **no** | native `.node` + libvips | 970,058 B (+ `@img/sharp-linux-arm64` 544 KB + `@img/sharp-libvips-linux-arm64` ~18 MB) | Apache-2.0 | Static `import sharp from "sharp"` at `dist/transformers.node-3zqr6k1w.js:768`. Required only for the native path / image features. |

## 3. Other external specifiers found in `dist/*.js`

| Specifier | Where | Bundled? | Can inline? | Type | Notes |
| --- | --- | --- | --- | --- | --- |
| `onnxruntime-web/webgpu` | `dist/transformers-web.js:2`, `dist/transformers-node-wasm.js:7966` | no | partial | JS bundle + external `.wasm` | Static import; resolves to `dist/ort.webgpu.bundle.min.mjs` (112 KB), which references `ort-wasm-simd-threaded.asyncify.wasm` by URL. With the plugin's injected global this bundle is loaded but its asyncify asset is not used. |
| bare `onnxruntime-web` (string + variable import) | `dist/index-5j3spfvd.js:1251` | no | no | package lookup | `requireFn.resolve("onnxruntime-web")`, then `import(import.meta.resolve(...))`, then `wasmPaths = dirname(entryPath)`. |
| `onnxruntime-node` | `dist/transformers.node-3zqr6k1w.js:7800`, `dist/transformers-node-wasm.js:7963` | no | no | native addon | `requireFromHere(...)`; unconditional in the node-wasm file. |
| `sharp` | `dist/transformers.node-3zqr6k1w.js:768` | no | no | native addon | Static ESM import; missing it is not classified as "native unavailable" without patch P2. |
| `bun:ffi` | `dist/index-5j3spfvd.js:775` (`FFI_SPECIFIER`) | no | no | Bun runtime builtin | Loaded via variable `import(FFI_SPECIFIER)`; failure is caught. Used for telemetry opt-out only. |
| `bun:sqlite` | `dist/index-ama2fw61.js:16844` (variable) | no | no | Bun runtime builtin | Selected at runtime under Bun. |
| `node:sqlite` | same selector | no | no | Node ≥22.5 builtin | Selected at runtime under Node; works on Node 24 without a flag (verified). |
| `node:*` builtins | 262 files; ~30 distinct specifiers | no | no | Node/Bun builtins | `node:crypto` (53 files), `node:fs` (48), `node:path` (42), `node:worker_threads` (24), `node:os` (22), `node:child_process` (15), `node:url`, `node:util`, `node:module`, `node:stream`, `node:zlib`, `node:dns/promises`, `node:https`, `node:net`, `node:timers/promises`, `node:async_hooks`, `node:buffer`, `node:events`, `node:inspector`. |
| `requireFromHere("onnxruntime-node")` | 4 occurrences (v1/v2 × node/node-wasm) | no | no | native addon | See above. |
| `import(pathToFileURL(installedPaths.encodingPath))` | `dist/index-jmy05xny.js:524` | no | no | package data file | Part of the ai-tokenizer fallback loader. |
| `${url}` / `${url2}` / `import(specifier)` | transformers bundles | n/a | n/a | template-literal dynamic imports | These are ONNX/transformers internal asset loaders, not npm specifiers. |

## 4. Transitive packages needed only because `onnxruntime-web` is external

These are **not** in the published `dist`; they must be vendored next to the
trimmed `onnxruntime-web` package.

| Package | Version (lockfile) | Type | Unpacked size | License |
| --- | --- | --- | --- | --- |
| `onnxruntime-common` | 1.24.0-dev.20251116-b39e144322 (nested under `onnxruntime-web/node_modules`) | pure JS | 561,805 B | MIT |
| `flatbuffers` | 25.9.23 | pure JS | 288,122 B | Apache-2.0 |
| `protobufjs` | 7.6.6 | pure JS | 2,948,443 B | BSD-3-Clause |
| `@protobufjs/*` | 7.6.6 family | pure JS | ~308 KB total | BSD-3-Clause |
| `long` | 5.3.2 | pure JS | 139,458 B | Apache-2.0 |
| `platform` | 1.3.6 | pure JS | 47,052 B | MIT |
| `guid-typescript` | 1.0.9 | pure JS | 4,549 B | ISC |

## 5. Publisher artifact sizes relevant to strategy choice

| Artifact | Size |
| --- | --- |
| npm tarball (published) | 6,655,885 B compressed |
| npm tarball unpacked | 31,155,525 B (dist ~32 MB) |
| Full `npm install --omit=dev` (with optional native) | 563 MB `node_modules` after install |
| `npm ci --omit=dev --omit=optional` | 254 MB `node_modules` |
| Trimmed self-contained artifact built in this task (dist + src + ai-tokenizer + trimmed onnxruntime-web) | **38,041,036 B unpacked; 9,441,570 B `.tar.gz`; 956 files** |
| Trimmed `onnxruntime-web` keep-set | ~14 MB (13 MB is `ort-wasm-simd-threaded.wasm`) |
| Trimmed `ai-tokenizer` keep-set | 4.7 MB (only `claude` encoding + entry) |
| Local embedding model downloaded at first use (`Xenova/all-MiniLM-L6-v2`) | 91,100,283 B in cache (ONNX 90.4 MB + tokenizer/config) |

## 6. Classification summary

- **Fully inlinable pure JS:** `@cortexkit/subc-client`, `@jitl/quickjs-*`,
  `@opencode-ai/plugin` (optional), `@opencode-ai/sdk`, `comment-json`,
  `jsonc-parser`, `quickjs-emscripten`, `zod`. These disappear into the re-bundle.
- **Not inlinable / must be shipped on disk:** `onnxruntime-web` (+ wasm),
  `onnxruntime-node` (native), `sharp` (native), `ai-tokenizer` (runtime
  `require`), and the `onnxruntime-web` transitive closure.
- **Runtime builtins (never bundlable):** `bun:ffi`, `bun:sqlite`,
  `node:sqlite`, all `node:*`.
- **Host-provided:** `@opencode-ai/plugin`, `@opencode-ai/plugin/tui`,
  `@opencode-ai/sdk/v2`, `@opencode/plugin/host`, `opentui:runtime-module:*`
  (TUI only).
