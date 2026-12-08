# Work report: `opencode-magic-context` research and third_party integration design

Date: 2026-12-07
Scope: research + design only. No build files were modified.

## 1. What the plugin is and upstream facts

**Magic Context** is a context-management plugin for coding agents. For OpenCode it
injects and maintains a managed context window across long sessions: it keeps
session history inside the model window, offloads older history to a historian
model, stores durable memory, and preserves the provider prompt cache. It does
not merely "inject a string"; it registers hooks, agent tools (`ctx_reduce`,
`ctx_expand`, `ctx_note`, `ctx_memory`, `ctx_search`), a background historian,
and a local SQLite-backed store.

| Fact | Value | Source |
| --- | --- | --- |
| Canonical repo | `cortexkit/magic-context` (renamed from `cortexkit/opencode-magic-context`) | https://github.com/cortexkit/magic-context |
| Release tag | `v0.49.125`, published 2026-12-07T16:39:26Z | https://github.com/cortexkit/magic-context/releases/tag/v0.49.125 |
| OpenCode plugin package | `@cortexkit/opencode-magic-context` | https://www.npmjs.com/package/@cortexkit/opencode-magic-context |
| Version | `0.49.125` (latest as of research) | https://registry.npmjs.org/@cortexkit%2Fopencode-magic-context/0.49.125 |
| License | MIT | repo `LICENSE`; `package.json` `"license": "MIT"` |
| Monorepo path | `packages/plugin` | https://github.com/cortexkit/magic-context/blob/master/STRUCTURE.md |
| Sibling packages | `@cortexkit/magic-context` (CLI), `@cortexkit/pi-magic-context` (Pi/OMP) | npm / STRUCTURE.md |
| Supported hosts | OpenCode 1.x and 2.x; OpenCode 2 needs plugin >= 0.43.0 | https://docs.cortexkit.io/magic-context/getting-started/opencode-2/ |
| OpenCode integration key | `plugin` array on 1.x, `plugins` array on 2.x (both read by 2.x) | https://opencode.ai/docs/plugins/ |

The repo rename is documented in commit `3bf4d4b`; the npm package names were
deliberately not renamed. The canonical `owner_repo` for `pin.json` is therefore
`cortexkit/magic-context`, while the package name retains the `opencode-` prefix.

## 2. Packaging and distribution findings

### 2.1 Distribution format

The plugin is an **npm package**, not a single TypeScript file and not a GitHub
release tarball:

- `package.json`: `"type": "module"`, `"main": "dist/index.js"`,
  `"exports": { ".": "./dist/index.js", "./tui": "./src/tui/entry.mjs" }`.
  Source: https://github.com/cortexkit/magic-context/blob/master/packages/plugin/package.json
- The published tarball contains `dist/` (1838 files), `src/` (352 files),
  `index.js`, `tui.js`, `package.json`, `README.md`.
- `index.js` is one line: `export { default } from "./dist/index.js";`. The real
  entry point imports ~40 internal chunk files under `dist/`.
- Package size: 6,655,885 bytes tarball, 2,194 files, 31,155,525 bytes unpacked.
- SHA-256 computed locally from the registry tarball:
  `f248b0987a00facbb3eff5726f82a122333727b5e917dc603ae48bf80837ebc7`.
  npm's own `dist.shasum` (SHA-1) is `98ec6ba061df391d731eaefac15f068a6f051bdc`;
  `dist.integrity` is
  `sha512-o/4HMP+kC2iMaGMDy73uZaB8cMI5uE1FcX/21onxBRODoig0FA5CcJIGdRqzZ5U8tssH39aVXx5yJembuv7NA==`.
- Deterministic pin is possible **by URL + sha256**:
  `https://registry.npmjs.org/@cortexkit/opencode-magic-context/-/opencode-magic-context-0.49.125.tgz`.

### 2.2 Runtime dependency closure is not in the tarball

`packages/plugin/package.json` declares ten runtime dependencies and two optional
native dependencies:

```text
dependencies: @cortexkit/subc-client 0.11.1, @jitl/quickjs-singlefile-cjs-release-asyncify 0.32.0,
              @opencode-ai/plugin ^1.17.11, @opencode-ai/sdk ^1.17.11, ai-tokenizer ^1.0.6,
              comment-json ^5.0.0, jsonc-parser ^3.3.1, onnxruntime-web 1.26.0-dev...,
              quickjs-emscripten ^0.32.0, zod ^4.6.6
optionalDependencies: onnxruntime-node 1.30.0, sharp ^0.35.0
peerDependencies: @opencode-ai/plugin >=1.15.0, @opentui/core, @opentui/solid, solid-js
```

The tarball has no `node_modules` and does not bundle these imports. A single
pinned npm tarball is therefore **not a runnable, hermetic artifact** on its own.

### 2.3 How OpenCode loads it

Per https://opencode.ai/docs/plugins/:

- Packages are registered in `opencode.json(c)` under `plugin` (OpenCode 1) or
  `plugins` (OpenCode 2), e.g.
  `"plugin": ["@cortexkit/opencode-magic-context@0.49.125"]`.
- OpenCode installs and resolves the package with its own package manager and
  loads it at server startup.
- Local plugin entries must be **directories**; a path to a single file is skipped.
- Direct `.ts`/`.js` files are discovered only under `.opencode/plugins/` or the
  global `~/.config/opencode/plugins/`; immediate plugin **package directories**
  are also discovered there.

So the plugin is consumed at **runtime by opencode**, not built or linked by Bazel.
Bazel can fetch and verify the tarball, but it cannot make opencode load it, and it
does not resolve the npm dependency graph.

### 2.4 GitHub releases

The GitHub release `v0.49.125` has **no uploaded assets** (Release API
`assets: []`). Only auto-generated source tarballs/zipballs exist; those are
workspace sources requiring Bun 1.4 and a full monorepo build, not a runnable
plugin. The npm tarball is the only prebuilt artifact.

## 3. Repo convention analysis

Reading `AGENTS.md`, `third_party/README.md`, `MODULE.bazel`, the template, and
the four representative packages yields these invariants.

### 3.1 Package layout

Every `third_party/<name>/` contains:

1. `BUILD.bazel` — exports `pin.json` and the module extension to
   `//third_party:__pkg__`, exports docs/license publicly, and defines the public
   alias. See `third_party/opencode/BUILD.bazel:1-46`,
   `third_party/yq/BUILD.bazel:1-43`, `third_party/jq/BUILD.bazel:14-42`.
2. `pin.json` — single source of truth. Binary pins carry
   `name, version, upstream, sha256, owner_repo, asset, binary, binary_sha256`
   (`third_party/opencode/pin.json:1-11`); source pins replace the binary fields
   with `source_only: true` and a non-empty `strip_prefix`
   (`third_party/jq/pin.json:1-10`).
3. `<name>-module-extension.bzl` — the only executable logic
   (`third_party/template/template-module-extension.bzl:1-112`).
4. `README.md`, plus `LICENSE`/`NOTICE` for redistributed binaries
   (`third_party/opencode/LICENSE`, `third_party/opencode/NOTICE`). This is not
   universal: `yq` and `jq` have no local LICENSE file.

### 3.2 Module extension shape

- Reads the pin with `ctx.read` + `json.decode`; validates required fields,
  https scheme, 64 lowercase hex digests, and that `asset` equals the upstream
  URL basename (`third_party/opencode/opencode-module-extension.bzl:36-57,122-130`,
  `third_party/yq/yq-module-extension.bzl:43-61`).
- Fetches with an integrity digest taken from the pin:
  `ctx.download_and_extract(..., sha256 = pin["sha256"], stripPrefix = ...)`
  (`opencode-...bzl:126-130`) or `ctx.download(..., sha256=..., executable=True)`
  for a bare binary (`yq-...bzl:112-117`).
- Optionally re-hashes the extracted binary and compares to `binary_sha256`
  (`opencode-...bzl:132-140`).
- **Generates the external `BUILD.bazel` in code** with
  `ctx.file("BUILD.bazel", _render_build_file(...))`; no overlay and no committed
  build file for the external repo (`opencode-...bzl:142`,
  `yq-...bzl:129`, `template-...bzl:81`).
- Exposes a `module_extension` with one `archive` tag class
  (`opencode-...bzl:155-173`).

`jq` is the source-vendored/overlay variant: it downloads a release **source**
tarball, installs committed generated files from `overlay/` (`third_party/jq/BUILD.bazel:29-35`),
and generates a compiling `BUILD.bazel` (`third_party/jq/jq-module-extension.bzl:105+`).
It is used only because jq must be compiled and needs configure/make outputs.

### 3.3 MODULE.bazel wiring

One `use_extension` / `archive` / `use_repo` triple per package, grouped together
(`MODULE.bazel:21-23` opencode, `:69-71` jq, `:73-75` yq). The repo is Bazel-only
bzlmod; no WORKSPACE (`AGENTS.md`, build-policy block).

### 3.4 Public boundary

Consumers depend on `//third_party/<name>:<name>`, never on `@repo//` directly.
The alias either selects a platform binary (`opencode/BUILD.bazel:32-46`,
`yq/BUILD.bazel:32-43`) or points straight at the external target
(`jq/BUILD.bazel:37-42`). For binaries the alias is tagged `manual` so wildcard
builds skip unsupported hosts.

### 3.5 Platform gating

Binary packages define a `config_setting` for the pinned platform, an
`unsupported_platform` rule that fails at analysis time, and a `select()` alias
(`opencode/BUILD.bazel:18-46`, `opencode/opencode-platform.bzl:1-7`,
`yq/BUILD.bazel:18-43`). This exists because `native_binary` would otherwise be
fetched/executed on the wrong host.

### 3.6 Verification

`third_party/BUILD.bazel:35-38` calls
`third_party_verify_all(subpackages(include = ["*"]), overrides = {})`.
`verify.bzl:24-62` auto-generates one test per direct subdirectory using the
directory basename, expecting `<basename>-module-extension.bzl` and `pin.json`.
`verifier.go` enforces the pin schema (`:142-300`), the generated-BUILD/public
surface (`:608-640`), the single top-level generated BUILD install
(`:774-812`), and the integrity fetch (`:822-875`). `tools/verify.sh:7-8` runs
`bazel build //...` and `bazel test //third_party/...`.

## 4. Recommended integration design (revised: self-contained dist)

**Revision note (2026-12-07):** the earlier recommendation — pin only the upstream
npm tarball and let opencode resolve its dependencies at runtime — is superseded.
The design now **rebuilds the plugin inside Bazel with the `third_party/bun`
toolchain** so the pinned artifact is self-contained: every pure-JS dependency is
inlined into the `dist` chunks, and the non-JS remainder (`onnxruntime-web` WASM,
`ai-tokenizer`, transitive JS) is vendored into the same directory. See
`CONCEPT_MAP.md` for the diagram.

### 4.1 Pattern: pinned inputs + in-repo Bun rebuild

Prerequisite: `third_party/bun` is present and its `bun_linux_aarch64` toolchain is
registered (glibc asset, exec-only; target stays musl). The plugin package then:

1. pins the upstream npm tarball (`source_only`), plus each runtime package tarball
   needed on disk, by sha256;
2. a module extension downloads and strips those archives into external repos;
3. an in-repo `bun_build` target applies P1/P2, re-bundles the published `dist`
   with all pure-JS deps inlined, copies the two variable-URL transformer files,
   and assembles the vendored runtime closure;
4. a public `:plugin` target (a `filegroup`) exposes the finished,
   self-contained directory.

This is a real build step, unlike the superseded "pin the tarball and stage it"
design, so the repo's ordinary `bazel build` now produces a loadable artifact.

### 4.2 Pinned inputs

`third_party/opencode-magic-context/pin.json` (base archive):

```json
{
  "name": "opencode-magic-context",
  "version": "0.49.125",
  "upstream": "https://registry.npmjs.org/@cortexkit/opencode-magic-context/-/opencode-magic-context-0.49.125.tgz",
  "sha256": "f248b0987a00facbb3eff5726f82a122333727b5e917dc603ae48bf80837ebc7",
  "owner_repo": "cortexkit/magic-context",
  "asset": "opencode-magic-context-0.49.125.tgz",
  "source_only": true,
  "strip_prefix": "package"
}
```

Runtime packages are pinned in a sibling manifest (one entry per tarball):
`onnxruntime-web`, `onnxruntime-common`, `ai-tokenizer`, `flatbuffers`,
`protobufjs`, `@protobufjs/*`, `long`, `platform`, `guid-typescript`. Each needs a
URL + sha256; the extension exposes them as one `@opencode_magic_context_runtime` repo (or one repo per
package). A committed lockfile records the exact resolved versions.

### 4.3 Rebuild target

The rebuild is a `bun_build` invocation (see `third_party/bun`) with:

- **patches** P1 (`requireFromHere("onnxruntime-node")` in `try/catch`) and P2
  (treat `cannot find package 'sharp'` as native-unavailable so auto falls back to
  WASM), applied to the extracted published `dist`;
- **8 entry points** (`index` + 7 workers) with
  `--target node --format esm --splitting --entry-naming '[name].[ext]'`;
- **externals** `onnxruntime-web`, `onnxruntime-node`, `sharp`, `@opencode-ai/plugin`
  (so the action needs no `node_modules` — verified 133 files / 11 MB);
- a **copy step** for `transformers-web.js` and the patched
  `transformers-node-wasm.js`, which are loaded by variable URL and not emitted.

### 4.4 Assembly and public target

The assembled directory is the deliverable:

```text
plugin/
├── dist/                 # rebuilt; pure-JS deps inlined
├── node_modules/
│   ├── onnxruntime-web/  # JS + ort-wasm-simd-threaded.wasm (13 MB)
│   └── ai-tokenizer/     # runtime createRequire() target
│   └── ...transitive...
├── src/  package.json  LICENSE  NOTICE
```

`BUILD.bazel` exposes `:plugin` as a `filegroup` over that tree (plus the
`pin.json`/extension exports). No platform `select()` is needed: the tree is
platform-independent JS + WASM.

### 4.5 What "all required dependencies in the dist JS" can actually mean

| Dependency kind | Where it lives | Why |
| --- | --- | --- |
| Pure JS (`zod`, `@opencode-ai/sdk`, `subc-client`, `comment-json`, `jsonc-parser`, `quickjs-emscripten`, `@jitl/quickjs-*`) | **inlined into `dist` chunks** | Bun bundles them; no separate install |
| `onnxruntime-web` | **vendored package** (JS + 13 MB `.wasm`) | resolved via `createRequire`/`import.meta.resolve` + `wasmPaths`; a `.wasm` cannot be a JS chunk |
| `ai-tokenizer` | **vendored package** | the plugin resolves it at runtime with `createRequire`; a bundled copy is dead code |
| `onnxruntime-node`, `sharp` | **omitted** | native/platform-specific; P2 falls back to WASM |
| Bun/Node builtins (`node:*`, `bun:sqlite`, `node:sqlite`, `bun:ffi`) | runtime | not bundlable |

So "all dependencies included" is satisfied as **one self-contained artifact with
no `npm install` at runtime**, but not as a literal single `.js` file: the WASM
asset, the runtime-`require`d tokenizer, and the worker entry files must remain
sidecars in the same tree.

### 4.6 Public target (the only deliverable)

The package exposes exactly one public target:

```starlark
filegroup(
    name = "plugin",
    srcs = [":assembled_tree"],
    visibility = ["//visibility:public"],
)
```

No staging, install path, rootfs copy, or `opencode.json(c)` registration is part
of this design. Consumers use the filegroup like any other artifact.

### 4.7 Licensing

The artifact now bundles third-party code, so carry an inventory: plugin `LICENSE`
(MIT, from tag `v0.49.125`), `NOTICE` with provenance and patch text, and
`THIRD_PARTY_LICENSES/` for MIT/Apache-2.0/BSD-3-Clause/ISC dependencies (notably
`onnxruntime-web`, which is MIT but ships no `LICENSE` file). The embedding model
is not bundled and remains a separate download/license.

## 5. Assumptions and open questions

- **A1 (needs verification):** opencode `2.4.5` satisfies the plugin's peer and
  OpenCode 2 adapter requirements; no runtime probe was run.
- **A2:** The `third_party/bun` toolchain is registered and exec-only (glibc); the
  rebuild runs on the exec platform while the target stays musl.
- **A3:** Runtime package tarballs can be pinned individually and assembled into
  `node_modules/` without running a package manager inside the Bazel sandbox.
- **A4:** Pure-JS deps are fully inlined by `bun build`; the WASM/tokenizer sidecars
  remain (see §4.5).
- **A5:** Native `onnxruntime-node`/`sharp` are intentionally omitted; WASM is the
  embedding path.

## 6. Exact next steps (do not execute)

1. Land `third_party/bun` + its registered glibc exec toolchain.
2. Create `third_party/opencode-magic-context/` with:
   - `pin.json` (base archive, §4.2) and a runtime-package manifest;
   - `opencode-magic-context-module-extension.bzl` (base + runtime downloads);
   - `patches/P1.patch`, `patches/P2.patch` and a `build/` provenance dir;
   - `rebuild.bzl` / `BUILD.bazel` with the `bun_build` target and `:plugin`
     `filegroup`;
   - `README.md`, `LICENSE`, `NOTICE`, `THIRD_PARTY_LICENSES/`.
3. Wire the extension and `use_repo` in `MODULE.bazel`; the Bun toolchain is
   already registered by step 1.
4. `bazel build //third_party/opencode-magic-context:plugin`, then a Node/Bun
   import + embedding-worker smoke, then `./tools/verify.sh`.
5. Expose `//third_party/opencode-magic-context:plugin` and run the Node/Bun load
   smoke; staging/install is out of scope for this package.
