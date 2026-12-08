# Bun as a Third-Party Toolchain — Concept Map

Scope: completed design analysis for adding `third_party/bun` and using Bun to
rebuild `@cortexkit/opencode-magic-context` inside Bazel. This is a
documentation artifact; no build files were modified.

The diagram is one fenced `text` block built on a fixed canvas. Verified:
**79 columns wide** (limit 100, target 80), **154 lines**, no tabs,
no East-Asian wide/fullwidth glyphs, all lines right-stripped. Glyph set is
box-drawing only, with `▼` arrowheads on their own rows.

```text
┌──────────────────────────────────────────────────────────────┐
│              BUN 1.4.4 AS THIRD_PARTY TOOLCHAIN              │
│              AND MAGIC-CONTEXT REBUILD PIPELINE              │
│                  completed design analysis                   │
└──────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────┐
│1  UPSTREAM   oven-sh/bun   v1.4.4 (MIT)                      │
│   release assets + signed SHASUMS256.txt(.asc)               │
└──────────────────────────────────────────────────────────────┘
                                │
                 ┌──────────────┴──────────────────────┐
                 ▼                                     ▼
┌────────────────────────────────┐    ┌────────────────────────────────┐
│GLIBC  bun-linux-aarch64.zip    │    │MUSL bun-linux-aarch64-musl.zip │
│51,644,673 B                    │    │47,867,331 B                    │
│sha256 baa6bb36...c7850e        │    │sha256 57f01b02...f65009        │
│binary bun-linux-aarch64/bun    │    │binary: ...-musl/bun            │
│host glibc 2.43 loader present  │    │needs /lib/ld-musl-aarch64.so.1 │
│RUNS on this host  [selected]   │    │FAILS to exec here  [REJ]       │
└────────────────────────────────┘    └────────────────────────────────┘
                 │
                 ▼
┌──────────────────────────────────────────────────────────────┐
│2  PIN   third_party/bun/pin.json                             │
│   fields: name/version/upstream/sha256/owner_repo/asset      │
│   asset=bun-linux-aarch64.zip  binary=.../bin                │
│   version=1.4.4  sha256=baa6bb36...c7850e                    │
│   glibc asset selected, not musl  [C]                        │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│3  EXTENSION   bun-module-extension.bzl                       │
│   repository_rule: read pin; ctx.download_and_extract        │
│   then generate @bun BUILD from code (bun_bin target)        │
│   wired in MODULE.bazel: use_extension/archive/use_repo      │
│   package BUILD exports pin+extension; alias tagged manual   │
│   no build_file overlay; verifier enforces this  [H]         │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│4  EXTERNAL REPO   @bun//:bun_bin                             │
│   unpacked glibc Bun executable, ~100 MB extracted  [M]      │
│   trusted prebuilt, not source-built; check signed           │
│   SHASUMS256.txt.asc (key F3DCC08A...A7B22B59)  [M]          │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│5  TOOLCHAIN REGISTRATION   MODULE.bazel                      │
│   toolchain_type = //third_party/bun:toolchain_type          │
│   bun_toolchain returns ToolchainInfo(bun=executable.bun)    │
│   toolchain(exec_compatible_with os:linux, cpu:aarch64)      │
│   register_toolchains("//third_party/bun:bun_linux_aarch64") │
│   only MODULE.bazel may register; repo has no precedent  [H] │
│   os/cpu constraints only; musl exec platform matches  [M]   │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6  RULE   bun_build (consumes the toolchain)                  │
│   attrs: srcs / entry_points / externals                     │
│   toolchains = ["//third_party/bun:toolchain_type"]          │
│   declare_directory output; ctx.actions.run(bun build ...)   │
│   sandbox env: HOME + BUN_INSTALL_CACHE_DIR                  │
│   sandbox has no network: externals must be pre-pinned  [H]  │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6a  NPM BASE   @cortexkit/opencode-magic-context@0.49.125     │
│    tarball sha256 f248b098...ebc7 (Bun >=1.4.2 required)     │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6b  PATCH published dist BEFORE build                         │
│    P1 wrap requireFromHere("onnxruntime-node") in try/catch  │
│    P2 "cannot find package 'sharp'" means native-unavailable │
│       so loader auto-falls back to WASM                      │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6c  BUN BUILD   (via bun_build toolchain)                     │
│    8 entries: index + 7 workers (embedding, migration, ...)  │
│    --target node --format esm --splitting                    │
│    --entry-naming '[name].[ext]' --external onnxruntime-*    │
│    --external sharp --external @opencode-ai/plugin           │
│    verified: 133 files / 11 MB with ZERO node_modules        │
│    output not bit-reproducible across Bun versions  [H]      │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6d  COPY transformers-web.js + patched                        │
│    transformers-node-wasm.js                                 │
│    loaded by variable URL, not emitted by bun build          │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6e  ASSEMBLE pinned runtime packages (option A)               │
│    onnxruntime-web ~14 MB (13 MB ort-wasm-simd-threaded.wasm)│
│    ai-tokenizer ~4.7 MB + closure: onnxruntime-common,       │
│    flatbuffers, protobufjs, @protobufjs/*, long, platform,   │
│    guid-typescript                                           │
│    @opencode-ai/plugin: index only; external/inline 49 KB    │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌──────────────────────────────────────────────────────────────┐
│6f  ARTIFACT   hermetic magic-context dist (rebuilt in Bazel) │
└──────────────────────────────────────────────────────────────┘
                                │
                                ▼
┌─────────────────────────────────────────────────────┐ ┌─────────────────────┐
│7  VERIFY                                            │ │OPTIONS: RUNTIME DEPS│
│   verify_bun auto-generated from                    │ │pick one; A = best   │
│   pin + BUILD + extension                           │ │A  RECOMMENDED       │
│   tools/verify.sh:                                  │ │  pin each tarball   │
│     bazel build //... ; bazel test //third_party/...│ │  no bun install     │
│   verifier.go has no bun_build / toolchain          │ │  hermetic/offline   │
│   concept; extend verifier  [H]                     │ │  vendor ~23 MB      │
│                                                     │ │B  BUN INSTALL       │
│   SCOPE: pin fields, generated BUILD,               │ │  bun_install repo   │
│   fetch sha256; NOT runtime load                    │ │  committed bun.lock │
│                                                     │ │  pinned offline     │
│   PLATFORM NOTE: target musl, Bun exec              │ │  BUN_INSTALL_CACHE  │
│   tool glibc; keep os/cpu constraints               │ │  --frozen-lockfile  │
│   only; avoid target_compatible_with                │ │  --offline; more    │
│                                                     │ │  moving parts [H]   │
│   IMPLEMENTATION: ~3-5 engineer-days                │ │C  VENDOR TARBALL    │
│   see REPORT.md defect log                          │ │  one prebuilt tree  │
│   artifact sha must be verified after               │ │  ~23 MB; opaque;    │
│   bun build (not bit-reproducible) [H]              │ │  least Bazel-native │
└─────────────────────────────────────────────────────┘ └─────────────────────┘
┌──────────────────────────────────────────────────────────────┐
│LEGEND                                                        │
│  ─ │        data / build flow (payload)                      │
│  ▼          arrowhead, on its own row                        │
│  ┌┐└┘├┤┬┴┼  box border / junction                            │
│  [C] critical  [H] high  [M] medium  [L] low                 │
│  [REJ] rejected path; [selected] chosen path                 │
│                                                              │
│EFFORT  3-5 engineer-days total                               │
│                                                              │
│ASSUMPTIONS                                                   │
│  Bun is pinned exactly at 1.4.4; host linux/aarch64          │
│  glibc 2.43, no /lib/ld-musl-aarch64.so.1                    │
│  Target platform is musl; Bun exec tool must be glibc        │
│  Counts: 1 toolchain, 1 rebuild target, 1 artifact dir       │
└──────────────────────────────────────────────────────────────┘
```

## Reading the map

- Solid `│`/`─` edges and `▼` arrowheads are the build/data flow. There are no
  dashed control edges in this map; registration edges are labelled in-box.
- `[C] [H] [M] [L]` are defect severities, defined in the in-diagram LEGEND.
- The two release boxes are a selection fork: only the glibc asset continues
  into `pin.json`; the musl asset is marked `[REJ]` because its dynamic loader
  is absent on the host.
- `OPTIONS` is the compact side panel. A is the recommended sourcing model
  (pin each runtime tarball, no `bun install`); B uses an offline locked
  `bun_install` repository rule; C ships one prebuilt vendor tree.
