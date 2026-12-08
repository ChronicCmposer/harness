# D1 report — in-repo Bun rebuild of opencode-magic-context

Date: 2026-12-08
Scope: replace the committed `third_party/opencode-magic-context/artifact.tar.gz`
with a real, reproducible `bazel build` from the pinned npm source tarball and
individually pinned runtime tarballs, using a pinned Bun 1.4.4 execution
toolchain.

Status: **Fixed** — the full acceptance gate passes, the archive is physically
gone, and the rebuilt plugin runs a real native ORT q8 inference.

## 1. Acceptance gate (exact commands + results)

```text
$ cd /var/lib/opencode/dev/harness
$ ! test -e third_party/opencode-magic-context/artifact.tar.gz
$ ! git ls-files --error-unmatch third_party/opencode-magic-context/artifact.tar.gz 2>/dev/null
PASS: no artifact.tar.gz file
PASS: artifact.tar.gz not tracked
tree-wide `find . -name artifact.tar.gz` (excluding .git): no hits
git tracked count: 0

$ bazel build //core:opencode_image
Target //core:opencode_image up-to-date:
  bazel-bin/core/opencode_image
Build completed successfully

$ bazel build //third_party/opencode-magic-context:plugin
Target //third_party/opencode-magic-context:plugin up-to-date:
  bazel-bin/third_party/opencode-magic-context/rebuilt.dir
Build completed successfully

$ ./tools/verify.sh
Executed 0 out of 27 tests: 27 tests pass.
VERIFY_EXIT=0

$ bazel test //third_party:verifier_test --test_output=errors
//third_party:verifier_test ... PASSED in 0.0s
Executed 0 out of 1 test: 1 test passes.

$ bazel test //core:opencode_image_test --test_output=errors
//core:opencode_image_test ... PASSED in 3.3s
Executed 0 out of 1 test: 1 test passes.
```

### Bun import smoke (built TreeArtifact)

```text
$ cd bazel-bin/third_party/opencode-magic-context/rebuilt.dir
$ bun -e 'const m=await import("./dist/index.js"); console.log(JSON.stringify(Object.keys(m.default)))'
["id","server","setup"]
```

### ORT q8 MiniLM inference smoke (composed image, bwrap + BUN_BE_BUN=1)

The image layers (`opencode_rootfs` + plugin + onnxruntime + model + config)
were composed into a scratch rootfs and the probe ran under
`bwrap ... --setenv BUN_BE_BUN 1 /bin/opencode /ort_infer_probe.cjs`:

```text
ORT_INFER inputs=input_ids,attention_mask,token_type_ids
ORT_INFER last_hidden_state dims=[1,16,384] type=float32
EXIT=0
```

(The `cpuinfo`/`cpuid` warnings are the known `/sys`-not-mounted bwrap artefact,
D10; the image itself has `/sys`.)

## 2. What changed (files)

New package `third_party/bun/`:

- `pin.json` — Bun 1.4.4 `bun-linux-aarch64.zip` (sha256
  `baa6bb36f51d6e58561e02bbea825038a9df454f673d6d776e8bbf86f8c7850e`) and the
  extracted `bun` binary sha256
  `354c2b049c716aca07b2e5cddb887928ac58950675d1258bb6312083917793b6`.
  Verified against the official `SHASUMS256.txt` for the release.
- `bun-module-extension.bzl` — downloads/extracts the glibc archive, re-hashes
  the binary, generates `@bun//:bun_bin`.
- `bun_build.bzl` — `bun_toolchain` (exec-only) and the `bun_build` rule
  (TreeArtifact output, `toolchains = ["//third_party/bun:toolchain_type"]`).
- `bun_build.sh` — sandboxed rebuild/assembly script.
- `BUILD.bazel` — `toolchain_type`, the aarch64 toolchain, public exports.
- `README.md`.

Rewritten `third_party/opencode-magic-context/`:

- `pin.json` — base npm source pin + `artifact_kind: "bun_build"`, 8 entry
  points, 4 externals, the P1/P2/P3 patch provenance, and 19 runtime package
  pins (URL + sha256 + dest + extraction mode).
- `opencode-magic-context-module-extension.bzl` — source/runtime downloads,
  exactly-once patch application, `node_modules` assembly, generated external
  BUILD.
- `BUILD.bazel` — `bun_build(name = "rebuilt", ...)` and the public
  `filegroup(name = "plugin", srcs = [":rebuilt"])`.
- `LICENSE`, `NOTICE`, `README.md` — updated licensing/provenance.
- **Deleted** `artifact.tar.gz` (9.4 MB). No fallback archive is committed.

Other:

- `MODULE.bazel` — `bun` extension + `use_repo`; registers
  `//third_party/bun:bun_linux_aarch64` (exec-only).
- `core/BUILD.bazel` — `magic_context_plugin_files` now consumes the
  TreeArtifact with `renames = {":plugin": REMOVE_BASE_DIRECTORY}` (no extra
  wrapper directory in the image).
- `third_party/verifier.go` — first-class `bun_build` artifact kind, runtime
  pin/patch checks, pin-derived runtime fetch acceptance, bun_build
  extension/project checks.
- `third_party/verifier_test.go` — new tests for each of the above.

## 3. How the build works

1. **Pinned inputs.** `pin.json` pins the npm base tarball (sha
   `f248b098…ebc7`) plus every sidecar tarball. `ctx.download*` verifies each
   sha256; a wrong URL/sha fails the fetch.
2. **Patches before bundling.** The extension extracts the published `dist`,
   then applies the data-driven `patches` array. Each `find` must occur exactly
   once (`content.count(find) != 1` → `fail`). Targets:
   - P1 (node chunk + node-wasm): `requireFromHere("onnxruntime-node")` →
     `try/catch` → `null`.
   - P2 (node chunk): `import sharp from "sharp"` → guarded
     `await import("sharp")`.
   - P3 (node chunk only): inject `session_options.intraOpNumThreads` from
     `MAGIC_CONTEXT_INTRA_OP_THREADS`, guarded by
     `typeof process !== "undefined" && process.env`.
3. **Runtime `node_modules`.** The extension assembles it from the pinned
   tarballs with no package manager: full extraction for the small pure-JS
   packages, `tar --strip-components=1` member extraction for the trimmed
   `onnxruntime-web` (5 dist files incl. the ~13 MB wasm + nested
   `onnxruntime-common`) and `ai-tokenizer` (10 files). `@opencode-ai/plugin`
   and its sole runtime dependency `zod` are vendored so the mandated external
   `--external @opencode-ai/plugin` still loads standalone.
4. **Bun rebuild.** `bun_build` runs with the registered toolchain:
   `bun build <index + 7 workers> --outdir <out>/dist --target node --format
   esm --splitting --entry-naming '[name].[ext]' --external onnxruntime-web
   --external onnxruntime-node --external sharp --external @opencode-ai/plugin`.
   It copies `transformers-web.js` and the patched `transformers-node-wasm.js`
   (loaded by variable URL, not emitted by Bun), then assembles `dist/`,
   `node_modules/`, `src/`, `package.json`, `LICENSE`, `NOTICE`.
5. **Verifier.** `artifact_kind: "bun_build"` activates extra checks:
   `runtime_packages` (https URL + 64-hex sha + safe dest + extraction mode),
   `patches` (P1/P2/P3 present, non-empty anchors, safe targets),
   `entry_points` under `dist/`, `externals`, and a `//third_party/bun:`
   toolchain. `ctx.download*` sha256 may come from the pin or from a loop over
   `pin["runtime_packages"]`; a literal sha is rejected. The extension must
   iterate pinned runtime packages, assert anchors exactly once, and must not
   reference `artifact.tar.gz`; the project BUILD must load the rule and
   reference the toolchain. No per-package verifier override is used.

Measured rebuilt tree: **41,621,104 B / 1,680 files**
(`dist` 12.2 MB/135 files, `src` 3.2 MB/352, `node_modules` 26.2 MB/1,188).

## 4. Self-review

- Deleted archive: absent from the working tree and from `git ls-files`.
- Base/runtime pins: base sha matches the agreed `f248b098…ebc7`; Bun sha
  matches the official release; every runtime tarball was downloaded and its
  sha256 recorded.
- Patches: confirmed present in the rebuilt output (`onnx_node_default = null`,
  `await import("sharp")`, `MAGIC_CONTEXT_INTRA_OP_THREADS`) and the image test
  independently asserts the P3 marker.
- Integration: `magic_context_plugin_tar` contains the plugin contents directly
  under `.../opencode-magic-context/` (no `rebuilt.dir` wrapper) and no
  `artifact.tar.gz`.
- Native runtime: ORT session creation + real `[1,16,384] float32` inference
  inside the composed image.
- Scope: only `MODULE.bazel`, `core/BUILD.bazel`, `third_party/verifier.go`,
  `third_party/verifier_test.go`, the new `third_party/bun/`, and
  `third_party/opencode-magic-context/` were changed. Pre-existing uncommitted
  work was left intact.

## 5. Remaining / newly-discovered defects

| ID | Severity | Status | Rationale / repro |
| --- | --- | --- | --- |
| R1 | Medium | Accepted (documented) | Runtime tarballs are fetched from fixed `registry.npmjs.org` URLs during Bazel fetch (the repo's `ctx.download` sha256 convention). "Offline" here means no `bun install`/registry *resolution*; a cache-cold truly air-gapped build still needs the pinned downloads. Repro: empty repository/disk caches + no network → fetch fails; pre-seeded caches build. |
| R2 | Low | Accepted | `bun build` output is not bit-stable across runs/versions (observed different chunk-hash suffixes between a scratch rebuild and the Bazel action). Bazel caches the action, so no artifact sha is pinned. Repro: clean-rebuild from a different Bun path and compare `dist/*.js` names. |
| R3 | Low | Accepted (extends D4) | The module extension shells out to host `mkdir`/`tar` for member extraction of `onnxruntime-web`/`ai-tokenizer`. Downloads remain sha256-verified. |
| R4 | Low | Accepted | `@opencode-ai/plugin` 1.19.6 + `zod` 4.1.8 are vendored beyond the sidecar list so the design-mandated `--external @opencode-ai/plugin` loads without a host package. If the host also provides the package, a duplicate copy exists; behavior is unchanged (the vendored copy is used from the plugin's own `node_modules`). |
| R5 | Low | Accepted | The npm tarball carries no `LICENSE` file; `LICENSE` is reproduced from upstream tag `v0.49.125` and provenance is recorded in `NOTICE`. |
| R6 | Low | Accepted | Only the v1 (`dist/index.js` + workers) build is produced, matching the previous bundle; `dist/v2` is not rebuilt. The pinned OpenCode 2.4.5 loads the v1 entry and the image smoke passes. |
| D2–D15 | — | Unchanged | Not touched by D1 except D6 (P3 is preserved and now applied pre-bundle). D3's verifier multi-param support remains. |

## 6. Assumptions / risks

- Bun output is not reproducible byte-for-byte; the guarantee is that
  `bazel build` regenerates the plugin from pinned, integrity-checked inputs with
  a pinned Bun version, not that it matches the old artifact hash.
- The runtime closure is complete for the paths exercised (plugin import, native
  ORT session/inference); the WASM embedding worker was not separately
  re-exercised in this pass, but its sidecars (`onnxruntime-web` + wasm,
  `ai-tokenizer`) are present and byte-identical to the previously validated
  tree.
- The toolchain is exec-only (glibc, linux/aarch64); the target remains musl and
  q8 is unchanged. No x86_64 Bun asset was added.
- Patch anchors are version-specific (`0.49.125` published `dist`); a plugin bump
  must update `pin.json` (targets/anchors/replacements) — the extension fails
  loudly if an anchor is missing or duplicated.
