# opencode-magic-context

Vendored (not built) `@cortexkit/opencode-magic-context` (MIT), the OpenCode
context-management plugin; its pinned version is recorded in `pin.json`.

## How it is staged

The package ships the **OpenCode-2 lane only** (`dist/v2/`). The upstream npm
tarball still contains the v1 `dist/` tree, `src/`, `index.js`, and `tui.js`;
the module extension prunes them during staging. `pin.json` pins:

- the upstream npm tarball as **source** (version and sha256 in `pin.json`);
- the complete runtime dependency closure by URL + sha256, each with a `dest`
  under `node_modules/` (`onnxruntime-web` + wasm, `ai-tokenizer`, the
  protobuf/flatbuffer closure, `@opencode-ai/plugin` + `zod`, and the pure-JS
  packages the upstream bundler inlined: `@cortexkit/subc-client`,
  `@opencode-ai/sdk`, `comment-json`, `jsonc-parser`, `quickjs-emscripten`,
  `@jitl/quickjs-*`, and their transitive deps);
- the `shipping` contract: lane `dist/v2`, server entry `dist/v2/server.js`,
  the paths/suffixes to prune, and the `package.json` entry adjustments;
- the P1/P2/P3/P4/P5 patches, their exact v2 targets, anchors, and replacements.

The module extension downloads and extracts the pinned tarball, deletes every
top-level `dist/` child except `v2`, removes `src/`, `index.js`, `tui.js`, and
the type-only `.d.ts`/`.d.ts.map` files, rewrites `package.json` so
`main`/`exports["."]` resolve to `dist/v2/server.js` (with no `./tui` export and
`oc-plugin: ["server"]`), applies each patch to the v2 transformer files (each
anchor must match exactly once), extracts the pinned runtime packages into
`node_modules/`, and supplies the vendored LICENSE/NOTICE alongside the
upstream `THIRD_PARTY_NOTICES.md`. Nothing is bundled or recompiled; there is
no Bun toolchain and no `bun build`.

`//third_party/opencode-magic-context:plugin` is a filegroup over the v2-only
staged tree, consumed by the image tar under the plugin root.

## Why `dist/v2/server.js`

OpenCode discovers a local plugin directory under
`~/.config/opencode/plugins/` and resolves its server entry through the
package manifest (`packages/plugin/src/host.ts`: `exports["."]`, then `main`).
The upstream `package.json` pointed `exports["."]` at the v1 `dist/index.js`;
the staged manifest points it at the v2 server. No root `server.js` shim is
required.

## Patches

| Patch | Change | Why |
| --- | --- | --- |
| P1 | `requireFromHere("onnxruntime-node")` → `try/catch`, fall back to `null` | Keeps the module importable when the native addon is absent, so the WASM fallback can run. Applied to the v2 node/node-wasm transformers files. |
| P2 | `import sharp from "sharp"` → guarded `await import("sharp")` in `try/catch`; image loader `else` branch throws lazily instead of at module evaluation | `sharp` is a native image dependency not shipped here; text-only embeddings must not fail at import. Applied to the v2 node transformers chunk. |
| P3 | default `session_options.intraOpNumThreads` from `MAGIC_CONTEXT_INTRA_OP_THREADS` when unset, guarded by `typeof process !== "undefined" && process.env` | Caps ORT's thread pool to the container's cgroup CPU quota. Applied to every v2 transformers file carrying the anchor. |
| P4 | compact the v2 `ctx_*` parameter descriptions, let `prompt_surface.tool_descriptions` override the smart-note-restricted `ctx_note` description, and register dreamer-only memory tools only when the dreamer is runnable | Cuts prompt tokens from duplicate tool-schema text and removes `ctx_memory_curate`/`ctx_memory_list` from catalogs where the dreamer cannot run. Applied to the v2 context chunk. |
| P5 | only recurse into `MAGIC_CONTEXT_STORAGE_ENTRIES` at the storage root during `tightenStorageTreeSync()` | Keeps the plugin from recursively chmodding unrelated `/data` entries (for example an executable under `/data/reminders-bridge`) to `0600`/`0700`. Applied to the v2 storage-permissions chunk. |

Every patch asserts exactly one occurrence per target; a missing or duplicated
anchor fails the repository rule loudly, as does a patch target outside the
shipped lane.

## Licensing

The plugin is MIT (`LICENSE`). `NOTICE` inventories the vendored runtime
packages. The embedding model is separate (`//third_party/magic-context-model`).
