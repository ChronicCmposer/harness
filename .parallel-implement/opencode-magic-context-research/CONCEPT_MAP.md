# Concept map: self-contained `opencode-magic-context` as `third_party/`

Revised design: instead of pinning only the upstream npm tarball (whose dependency
closure is resolved at runtime by opencode), this design **rebuilds the plugin
inside Bazel with the `third_party/bun` toolchain** so that every pure-JS
dependency is inlined into the `dist` chunks, and the remaining non-JS runtime
pieces (`onnxruntime-web` WASM, `ai-tokenizer`, transitive JS) are vendored into
the same pinned artifact. Result: a self-contained plugin directory that needs
**no `npm install` at runtime**. The only public deliverable is the
`//third_party/opencode-magic-context:plugin` filegroup.

Pinned base: `@cortexkit/opencode-magic-context@0.49.125`, npm tarball sha256
`f248b0987a00facbb3eff5726f82a122333727b5e917dc603ae48bf80837ebc7`.

Diagram verified at **88 columns maximum**, no tabs, no wide glyphs.

```text
┌──────────────────────────────────────────────────────────────────────────────────────┐
│SELF-CONTAINED magic-context as third_party/opencode-magic-context                    │
│goal: one pinned plugin directory; NO npm install at runtime                          │
│Bun rebuilds dist and inlines every pure-JS dependency                                │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                     (1) pin inputs
┌──────────────────────────────────────────────────────────────────────────────────────┐
│INPUTS  (all pinned by sha256)                                                        │
│base    @cortexkit/opencode-magic-context@0.49.125                                    │
│        npm tarball f248b098...ebc7   source_only=true                                │
│runtime onnxruntime-web + ai-tokenizer + transitive closure                           │
│        pinned per-package tarballs (option A: no install)                            │
│tool    //third_party/bun:bun_linux_aarch64 (exec-only glibc)                         │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                (2) download_and_extract
┌──────────────────────────────────────────────────────────────────────────────────────┐
│MODULE EXTENSION  opencode-magic-context-module-extension.bzl                         │
│@opencode_magic_context             base npm package (stripped 'package/')            │
│@opencode_magic_context_runtime     vendored runtime packages                         │
│wired with use_extension / archive / use_repo                                         │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                       (3) rebuild
┌──────────────────────────────────────────────────────────────────────────────────────┐
│PATCH  published dist before bundling                                                 │
│P1 requireFromHere('onnxruntime-node')  -> try/catch                                  │
│P2 'cannot find package sharp' -> native-unavailable -> WASM                          │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                            ▼
┌──────────────────────────────────────────────────────────────────────────────────────┐
│BUN BUILD  (bun_build rule via //third_party/bun toolchain)                           │
│8 entries: index + 7 workers   --target node --format esm                             │
│--splitting --entry-naming '[name].[ext]'                                             │
│--external onnxruntime-web --external onnxruntime-node                                │
│--external sharp --external @opencode-ai/plugin                                       │
│pure-JS deps INLINED: zod, @opencode-ai/sdk, subc-client,                             │
│comment-json, jsonc-parser, quickjs-emscripten, @jitl/*                               │
│verified: 133 files / 11 MB with ZERO node_modules                                    │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                        (4) copy
┌──────────────────────────────────────────────────────────────────────────────────────┐
│COPY  files loaded by variable URL (not emitted by bun build)                         │
│transformers-web.js + patched transformers-node-wasm.js                               │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                      (5) assemble
┌──────────────────────────────────────────────────────────────────────────────────────┐
│ASSEMBLE self-contained plugin tree                                                   │
│dist/         rebuilt; pure-JS deps inlined                                           │
│node_modules/ onnxruntime-web (JS + 13 MB ort-*.wasm)                                 │
│              ai-tokenizer + transitive closure                                       │
│src/  package.json  LICENSE  NOTICE                                                   │
│=> no runtime npm install; loadable directory artifact                                │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                       (6) expose
┌──────────────────────────────────────────────────────────────────────────────────────┐
│PUBLIC TARGET   //third_party/opencode-magic-context:plugin                           │
│filegroup over the assembled self-contained tree                                      │
│only deliverable; no staging/install/registration step                                │
└──────────────────────────────────────────────────────────────────────────────────────┘
                                            │
                                       (7) verify
┌──────────────────────────────────────────────────────────────────────────────────────┐
│VERIFY                                                                                │
│bazel build //third_party/opencode-magic-context:plugin                               │
│node/bun import smoke + embedding worker (bundled WASM)                               │
│artifact sha256 re-checked (bun build not bit-stable)                                 │
│verify_opencode_magic_context + tools/verify.sh                                       │
└──────────────────────────────────────────────────────────────────────────────────────┘

┌──────────────────────────────────────────────────────────────────────────────────────┐
│REALITY CHECK - what 'in dist JS' means                                               │
│INLINED (pure JS, baked into dist chunks):                                            │
│  zod, @opencode-ai/sdk, subc-client, comment-json,                                   │
│  jsonc-parser, quickjs-emscripten, @jitl/quickjs-*                                   │
│SIDECAR (cannot be inlined, shipped in the same tree):                                │
│  onnxruntime-web: createRequire/import.meta.resolve                                  │
│  + env.wasm.wasmPaths; 13 MB .wasm asset                                             │
│  ai-tokenizer: runtime createRequire()d copy                                         │
│OMITTED (native, WASM fallback via P2):                                               │
│  onnxruntime-node, sharp                                                             │
│NOT POSSIBLE: one literal .js file (workers spawn by URL)                             │
└──────────────────────────────────────────────────────────────────────────────────────┘

┌──────────────────────────────────────────────────────────────────────────────────────┐
│ASSUMPTIONS / LIMITS                                                                  │
│pin.json is the single source of truth                                                │
│Bun toolchain is exec-only (glibc); target stays musl                                 │
│artifact is platform-independent JS + WASM                                            │
│~91 MB embedding model still downloads on first use                                   │
│native ONNX/sharp parity needs per-platform artifacts                                 │
└──────────────────────────────────────────────────────────────────────────────────────┘
```
