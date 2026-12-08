# VENDOR_REPORT — D1 redesign to vendor-don't-build (1A)

Date: 2026-12-08
Repo: `/var/lib/opencode/dev/harness` (Bazel 9.3.3, bzlmod, linux/arm64)
Design: **1A — vendor, don't build.** Bazel fetches/extracts/patches/assembles
only. No bundler, no `bun build`, no `third_party/bun`.

Status: **Complete and verified.** The full published package (`dist/` +
`dist/v2/` + `src/` + entry files) is staged verbatim, the complete pinned
runtime closure is assembled, all P1/P2/P3 targets (v1 and v2) are patched,
Bun is gone, and the full gate is green.

## 1. Exact gate results

All commands from `/var/lib/opencode/dev/harness`.

```text
$ bazel build //third_party/opencode-magic-context:plugin
INFO: Build completed successfully, 1 total action

$ bazel build //core:opencode_image
INFO: Build completed successfully, 1 total action

$ bazel test //third_party:verifier_test --test_output=errors --nocache_test_results
//third_party:verifier_test                              PASSED in 0.0s
Executed 1 out of 1 test: 1 test passes.

$ ./tools/verify.sh
Executed 0 out of 26 tests: 26 tests pass.
# exit 0 (VERIFY_EXIT=0; also ran uncached earlier: 26/26 pass)

$ bazel test //core:opencode_image_test --test_output=errors --nocache_test_results
//core:opencode_image_test                               PASSED in 3.5s
Executed 1 out of 1 test: 1 test passes.
```

Build-path cleanliness:

```text
$ test ! -e third_party/bun && echo PASS: no third_party/bun
PASS: no third_party/bun
$ ! grep -rq "bun_build\|third_party/bun" third_party/opencode-magic-context MODULE.bazel
PASS: no bun_build/third_party/bun refs
$ grep -c bun MODULE.bazel.lock
0
```

(The only remaining `bun_build`/`third_party/bun` strings in the tree are in
`third_party/verifier.go` and `verifier_test.go`, as negative assertions that
reject the removed path, plus historical reports.)

### Verbatim staging proof

`diff -rq` of the staged external repo against the pinned tarball
(`sha256 f248b098…ebc7`) shows **only the 6 expected patched files**; `src/`,
`index.js`, `tui.js`, `package.json`, `README.md` are byte-identical:

```text
UPSTREAM/dist/transformers.node-3zqr6k1w.js      != STAGED  (P1+P2+P3)
UPSTREAM/dist/transformers-node-wasm.js          != STAGED  (P1+P3)
UPSTREAM/dist/transformers-web.js                != STAGED  (P3)
UPSTREAM/dist/v2/transformers.node-hj754h7s.js   != STAGED  (P1+P2+P3)
UPSTREAM/dist/v2/transformers-node-wasm.js       != STAGED  (P1+P3)
UPSTREAM/dist/v2/transformers-web.js             != STAGED  (P3)
src identical; index.js/tui.js/package.json/README.md identical
```

Counts in the staged tree: `dist/` **141 files**, `dist/v2/` **285 files**,
`node_modules/` **1535 files**; no `BUILD.bazel`/`REPO.bazel`/`_pkgs/` leak into
the image tar.

### Patch assertions

```text
static `import sharp from "sharp"` in dist or dist/v2 : none
P1 marker (onnx_node_default = null) : v1 node, v1 node-wasm, v2 node, v2 node-wasm
P2 marker (await import("sharp"))     : v1 node, v2 node
P3 marker (MAGIC_CONTEXT_INTRA_OP_THREADS) : all 6 transformers files
```

### Import smoke (staged tree, both hosts)

```text
$ bun  -e 'const m=await import("./dist/index.js"); console.log(JSON.stringify(Object.keys(m.default)))'
["id","server","setup"]
$ node -e 'import("./dist/index.js").then(m=>console.log(JSON.stringify(Object.keys(m.default))))'
["id","server","setup"]
$ bun/node import("./dist/v2/server.js")
V2_KEYS=["default","isOpenCode2HostContext","setup"]
```

### ORT q8 inference smoke (composed image, bwrap + BUN_BE_BUN=1)

Composed `opencode_rootfs` + plugin + onnxruntime + model + config tars and
ran an `InferenceSession` on `model_quantized.onnx` with 16 tokens:

```text
ORT_INFER inputs=input_ids,attention_mask,token_type_ids
ORT_INFER last_hidden_state dims=[1,16,384] type=float32
```

(The `cpuinfo`/`cpuid` warnings are the known `/sys`-not-mounted bwrap artefact,
D10; the real image has `/sys`.)

## 2. What changed

- **Deleted** `third_party/bun/` (extension, pin, toolchain/rule, Go tool,
  tests, README).
- **MODULE.bazel** — removed the `bun` use_extension/use_repo and the
  `//third_party/bun:bun_linux_aarch64` `register_toolchains`. `MODULE.bazel.lock`
  regenerated with no Bun entries.
- **third_party/opencode-magic-context/pin.json** — removed `artifact_kind`,
  `bun_toolchain`, `entry_points`, `externals`. Added the full runtime closure
  (39 packages) and the 12-entry patch matrix (v1 + v2).
- **opencode-magic-context-module-extension.bzl** — rewritten as a
  vendor-don't-build extractor: verbatim `download_and_extract`, per-target
  exactly-once patches, full-closure node_modules, LICENSE/NOTICE copy, and a
  generated `tree`/`package_json` BUILD. It rejects legacy Bun fields and
  duplicates/missing dests.
- **BUILD.bazel (plugin)** — `:plugin` is now a public `filegroup` over the
  external repo `:tree` (no `bun_build`, no TreeArtifact action).
- **core/BUILD.bazel** — `magic_context_plugin_files` consumes the filegroup
  with `strip_prefix = "/"` (preserves `dist/`, `dist/v2/`, `node_modules/`
  paths); `REMOVE_BASE_DIRECTORY` is no longer used/loaded.
- **third_party/verifier.go / verifier_test.go** — replaced all Bun checks with
  the vendored contract: `checkVendoredPin` (complete runtime packages + safe
  unique dests/shas, find/replace patches, P1/P2/P3, dist/v2 coverage, legacy
  field rejection), `checkVendoredProject` (no Bun references), and
  `checkVendoredExtension` (pin loops for runtime + patches, exactly-once
  assertion, no archive/Bun). New unit/integration tests cover each.
- **README.md / NOTICE** — describe 1A, the closure, and the patch matrix.

## 3. Dependency closure (39 pinned npm tarballs)

Every entry is an individually sha256-pinned `registry.npmjs.org` tarball.
`members` entries are trimmed to the listed published files; `full` entries are
extracted whole under `stripPrefix = "package"`.

| Package | Version | Mode | Dest |
| --- | --- | --- | --- |
| `onnxruntime-web` | 1.26.0-dev.20260416-b7804b056c | members | `node_modules/onnxruntime-web` |
| `onnxruntime-common` | 1.24.0-dev.20251116-b39e144322 | full | `node_modules/onnxruntime-web/node_modules/onnxruntime-common` |
| `ai-tokenizer` | 1.0.7 | members | `node_modules/ai-tokenizer` |
| `protobufjs` | 7.6.6 | full | `node_modules/protobufjs` |
| `flatbuffers` | 25.9.23 | full | `node_modules/flatbuffers` |
| `long` | 5.3.2 | full | `node_modules/long` |
| `platform` | 1.3.6 | full | `node_modules/platform` |
| `guid-typescript` | 1.0.9 | full | `node_modules/guid-typescript` |
| `@protobufjs/aspromise` | 1.1.2 | full | `node_modules/@protobufjs/aspromise` |
| `@protobufjs/base64` | 1.1.2 | full | `node_modules/@protobufjs/base64` |
| `@protobufjs/codegen` | 2.0.5 | full | `node_modules/@protobufjs/codegen` |
| `@protobufjs/eventemitter` | 1.1.1 | full | `node_modules/@protobufjs/eventemitter` |
| `@protobufjs/fetch` | 1.1.1 | full | `node_modules/@protobufjs/fetch` |
| `@protobufjs/float` | 1.0.2 | full | `node_modules/@protobufjs/float` |
| `@protobufjs/path` | 1.1.2 | full | `node_modules/@protobufjs/path` |
| `@protobufjs/pool` | 1.1.0 | full | `node_modules/@protobufjs/pool` |
| `@protobufjs/utf8` | 1.1.2 | full | `node_modules/@protobufjs/utf8` |
| `@opencode-ai/plugin` | 1.19.6 | full | `node_modules/@opencode-ai/plugin` |
| `zod` | 4.1.8 | full | `node_modules/zod` |
| `@cortexkit/subc-client` | 0.11.1 | full | `node_modules/@cortexkit/subc-client` |
| `@jitl/quickjs-singlefile-cjs-release-asyncify` | 0.32.0 | full | `node_modules/@jitl/quickjs-singlefile-cjs-release-asyncify` |
| `@jitl/quickjs-ffi-types` | 0.32.0 | full | `node_modules/@jitl/quickjs-ffi-types` |
| `quickjs-emscripten` | 0.32.0 | full | `node_modules/quickjs-emscripten` |
| `quickjs-emscripten-core` | 0.32.0 | full | `node_modules/quickjs-emscripten-core` |
| `@jitl/quickjs-wasmfile-debug-sync` | 0.32.0 | full | `node_modules/@jitl/quickjs-wasmfile-debug-sync` |
| `@jitl/quickjs-wasmfile-release-sync` | 0.32.0 | full | `node_modules/@jitl/quickjs-wasmfile-release-sync` |
| `@jitl/quickjs-wasmfile-debug-asyncify` | 0.32.0 | full | `node_modules/@jitl/quickjs-wasmfile-debug-asyncify` |
| `@jitl/quickjs-wasmfile-release-asyncify` | 0.32.0 | full | `node_modules/@jitl/quickjs-wasmfile-release-asyncify` |
| `@opencode-ai/sdk` | 1.17.11 | full | `node_modules/@opencode-ai/sdk` |
| `comment-json` | 5.0.0 | full | `node_modules/comment-json` |
| `esprima` | 4.0.1 | full | `node_modules/esprima` |
| `array-timsort` | 1.0.3 | full | `node_modules/array-timsort` |
| `jsonc-parser` | 3.3.1 | full | `node_modules/jsonc-parser` |
| `cross-spawn` | 7.0.6 | full | `node_modules/cross-spawn` |
| `path-key` | 3.1.1 | full | `node_modules/path-key` |
| `shebang-command` | 2.0.0 | full | `node_modules/shebang-command` |
| `shebang-regex` | 3.0.0 | full | `node_modules/shebang-regex` |
| `which` | 2.0.2 | full | `node_modules/which` |
| `isexe` | 2.0.0 | full | `node_modules/isexe` |

`sharp` (optional native image dep) and `onnxruntime-node` are intentionally not
in this tree: `sharp` is guarded by P2, and `onnxruntime-node` is supplied by the
separate `//third_party/onnxruntime-node` image layer.

## 4. Patch matrix (file × patch)

| File | P1 | P2 | P3 |
| --- | --- | --- | --- |
| `dist/transformers.node-3zqr6k1w.js` | yes | yes | yes |
| `dist/transformers-node-wasm.js` | yes | — | yes |
| `dist/transformers-web.js` | — | — | yes |
| `dist/v2/transformers.node-hj754h7s.js` | yes | yes | yes |
| `dist/v2/transformers-node-wasm.js` | yes | — | yes |
| `dist/v2/transformers-web.js` | — | — | yes |

Each entry asserts the anchor occurs exactly once; a missing target or a
0/2+ anchor count fails the repository rule. P3 is applied to every file that
carries its anchor (including the web variants, where the `process` guard keeps
it browser-safe).

## 5. Self-review

- `git status`/`git diff` scoped to D1: `MODULE.bazel`, `MODULE.bazel.lock`,
  `core/BUILD.bazel`, `third_party/verifier.go`, `third_party/verifier_test.go`,
  and `third_party/opencode-magic-context/` (all untracked before this task).
  Unrelated pre-existing uncommitted work was not touched.
- 1A is actually implemented: no bundler/Bun; full `dist/` + `dist/v2/`
  verbatim; 39-package closure with no missing dest; all 12 patch targets
  applied; `:plugin` is a full-tree filegroup; gate green.
- `dist/v2` imports `@opencode-ai/plugin` (not `@opencode/plugin`); the v2
  build recipe externalized `@opencode/plugin`, but the shipped v2 code has no
  static import of it, so nothing additional was needed. Verified by import
  smoke.

## 6. Remaining / new defects

Added to `DEFECTS.md` (existing table format):

| ID | Severity | Status | Rationale |
| --- | --- | --- | --- |
| V1 | Medium | Accepted | Verbatim staging + full closure grows the plugin tar to ~76 MB (dist 32 MB, dist/v2 13 MB, node_modules 47 MB; ~41 MB transient `_pkgs` excluded). |
| V2 | Low | Accepted | `@opencode-ai/plugin`'s unused v2 exports declare `effect`/`@ai-sdk/provider`/`sdk@1.19.6`; the consumed `dist/index.js -> tool.js` imports only `zod`, so they are not vendored. |
| V3 | Low | Accepted | v2 externalized `@opencode/plugin` but shipped code has no static import; not vendored. |
| V4 | Low | Needs verification | v2 import smoke passes, but the pinned OpenCode 2.4.5 image still selects v1; OpenCode-2 host-lane behavior is not exercised end-to-end. |
| V5 | Low | Accepted | Host `mkdir`/`tar` still used for member extraction of the trimmed `onnxruntime-web`/`ai-tokenizer` tarballs (extends D4/R3); downloads remain sha256-verified. |

D1 → Fixed; R2 → Fixed (no bundler); R6 → Fixed (v2 staged+patched); G1/G3 →
Obsolete/Fixed (Bun package deleted). D2–D15 unchanged.

## 7. Assumptions / risks

- The staged tree is byte-identical to the pinned npm artifact except the six
  deterministic patch files; Bazel still downloads pinned tarballs at fetch time
  (repo convention, R1), so a cache-cold air-gapped build needs pre-seeded
  caches.
- `dist/v2` is the OpenCode-2 lane; it is staged and patched but the current
  pinned host exercises v1. A future v2 host should be smoke-tested (V4).
- The pure-JS packages the upstream bundler inlined are vendored for closure
  completeness even though the shipped code does not import them at runtime;
  this is intended by 1A and costs ~15 MB.
- Patch anchors are version-specific (`0.49.125`); a plugin bump must update the
  targets/anchors/replacements, and the build fails loudly if they drift.
