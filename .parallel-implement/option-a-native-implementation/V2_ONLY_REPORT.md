# V2_ONLY_REPORT — ship only the OpenCode-2 lane

Date: 2026-12-08
Repo: `/var/lib/opencode/dev/harness` (Bazel 9.3.3, bzlmod, linux/arm64)
Scope: vendored `third_party/opencode-magic-context` now ships `dist/v2/` only.

Status: **Complete and verified.** OpenCode 2.4.5 discovers the local plugin and
loads `dist/v2/server.js`; v1 `dist/`, `src/`, `tui.js`, `./tui`, and the TUI
`oc-plugin` member are gone from the shipped tree. The v2 server runs its setup
(creates `/data/context.db`, storage markers, and `rpc/`).

## 1. Exact gate results

All commands from `/var/lib/opencode/dev/harness`.

```text
$ bazel build //third_party/opencode-magic-context:plugin
INFO: Build completed successfully, 1 total action

$ bazel build //core:opencode_image
INFO: Build completed successfully, 5 total actions
Target //core:opencode_image up-to-date: bazel-bin/core/opencode_image

$ bazel test //third_party:verifier_test --test_output=errors --nocache_test_results
//third_party:verifier_test                              PASSED in 0.0s
Executed 1 out of 1 test: 1 test passes.

$ ./tools/verify.sh
Executed 23 out of 26 tests: 26 tests pass.        # exit 0

$ bazel test //core:opencode_image_test --test_output=errors --nocache_test_results
//core:opencode_image_test                               PASSED in 2.7s
Executed 1 out of 1 test: 1 test passes.
```

## 2. Real OpenCode 2.4.5 load (the gate that matters)

Composed the real image layers (`opencode_rootfs.tar.gz` + the four
`magic_context_*_tar.tar`) into a scratch rootfs, then ran OpenCode with a clean
environment (`bwrap --clearenv`; host `OPENCODE_CONFIG_CONTENT` would otherwise
leak plugin paths):

```text
$ bwrap --bind "$R" / --dev /dev --proc /proc --tmpfs /tmp --clearenv \
    --setenv HOME /root --setenv XDG_CONFIG_HOME /root/.config \
    --setenv PATH /usr/bin:/bin --setenv MAGIC_CONTEXT_STORAGE_DIR /data \
    --setenv ORT_DISABLE_TELEMETRY 1 --chdir / \
    /bin/opencode --print-logs --log-level debug run "hello"

timestamp=... level=INFO run=0122580f msg="loading plugin" \
  id=/root/.config/opencode/plugins/opencode-magic-context \
  entrypoint=file:///root/.config/opencode/plugins/opencode-magic-context/dist/v2/server.js \
  http.span=62 role=server
```

There is **no** `failed to load plugin` line for magic-context. The plugin then
initialized its storage (concrete v2 setup side effects), proving module
evaluation and `setup` ran:

```text
/var/tmp/v2smoke.qHSp0y/data/context.db                        1064960 bytes
/var/tmp/v2smoke.qHSp0y/data/model-context-limits-opencode2.json  1224 bytes
/var/tmp/v2smoke.qHSp0y/data/.storage-permissions-v1                 2 bytes
/var/tmp/v2smoke.qHSp0y/data/rpc/                                (directory)
```

(The run itself later stalls on unavailable network services — models.dev/MCP —
unrelated to the plugin; the entry selection and setup complete before that.)

## 3. Entry-mapping evidence

OpenCode 2.4.5 source at `/var/tmp/opencode-latest-src` (v2.4.5):

- `packages/core/src/plugin/source-directory.ts` — auto-discovery scans
  `["plugin", "plugins"]` under each config directory; our directory is
  `~/.config/opencode/plugins/opencode-magic-context`.
- `packages/plugin/src/host.ts` `Host.resolve` — when the directory has a
  `package.json` with a string `name` and an `exports` map it resolves the
  server as `entry(["server", ""])` through the package manifest; otherwise it
  falls back to `directory/server` then `directory/index`. `resolveModule` is
  `Bun.resolveSync` (`packages/util/src/runtime/import.bun.ts`).
- `packages/core/src/plugin/module.ts` — the loaded module must export
  `default` with `id` plus an `effect` or `setup`.

Therefore the correct mapping is the package manifest, not a root `server.js`
shim. The extension now rewrites:

```json
"main": "dist/v2/server.js",
"exports": { ".": { "import": "./dist/v2/server.js" } },
"oc-plugin": ["server"],
"files": ["dist/v2", "README.md"]
```

`oc-plugin` is not read by OpenCode 2.4.5 (`grep -rn "oc-plugin"` over the
v2.4.5 source tree returns nothing); it is kept only as `["server"]` to match
the requested scope and older hosts. No root shim was added.

Import smoke of the staged package root:

```text
$ node -e 'const m=await import("@cortexkit/opencode-magic-context"); ...'
["default","isOpenCode2HostContext","setup"]  default keys ["id","setup"]  id=@cortexkit/opencode-magic-context
```

## 4. Shipped-tree proof

```text
$ stat -c%s bazel-bin/core/magic_context_plugin_tar.tar
58040320                       # ~55.4 MiB (was ~76 MiB)
$ tar tf ... | grep -c '/dist/v2/'                       -> 229 (dirs+files)
$ tar tf ... | grep -E '^<plugin>/dist/([^v]|v[^2])'     -> 0
$ tar tf ... | grep -E '^<plugin>/dist/index\.js$'       -> 0
$ tar tf ... | grep -E '^<plugin>/src/'                  -> 0
$ tar tf ... | grep -E '^<plugin>/tui\.js$'              -> 0
$ tar tf ... | grep -E '^<plugin>/' | grep -v node_modules | grep -E '\.(ts|tsx)$' -> 0
```

These `.ts`/`src` checks are scoped to the plugin package root (excluding the
pinned `node_modules/` closure, which necessarily retains upstream-published
`.ts`/`.d.ts` sources inside dependencies). Non-`node_modules` plugin tree =
**131 files**: 127 `dist/v2/*.js`, adjusted `package.json`, `README.md`,
`LICENSE`, `NOTICE`. The 39-package `node_modules/` closure is intact (1535
files). `dist/v2` runtime JS has **0** imports escaping to parent `dist/`.

Patches in the staged tree: P1 in both v2 node/node-wasm chunks, P2 in
`transformers.node-hj754h7s.js`, P3 in all three v2 transformers chunks; **0**
static `import sharp from "sharp"` remain.

## 5. ORT q8 smoke (v2 lane)

```text
ORT_INFER inputs=input_ids,attention_mask,token_type_ids
ORT_INFER last_hidden_state dims=[1,16,384] type=float32
```

(`cpuinfo`/`cpuid` warnings are the known bwrap `/sys`-not-mounted artefact,
D10.)

## 6. Files changed

- `third_party/opencode-magic-context/pin.json` — removed the 6 v1 patch
  entries (now 6 v2-only patches); added the `shipping` contract (lane, server
  entry, prune paths/suffixes, package adjustments).
- `third_party/opencode-magic-context/opencode-magic-context-module-extension.bzl`
  — validates `shipping`; prunes `dist/` to `v2`; deletes `src`, `index.js`,
  `tui.js`, `.d.ts`/`.d.ts.map`; rewrites `package.json`; applies only v2
  patches (targets outside the lane fail the repository rule).
- `third_party/opencode-magic-context/BUILD.bazel` — comment updated to the
  v2-only boundary.
- `third_party/opencode-magic-context/README.md` — documents v2-only staging
  and the entry-mapping rationale.
- `core/BUILD.bazel` — comment updated; tar staging unchanged (still consumes
  `:plugin`).
- `third_party/verifier.go` — added `checkShipping` (lane/entry/prune/package
  contract); patch targets must live under `dist/v2` (v1 targets rejected);
  vendored-extension checks require pruning + package rewrite.
- `third_party/verifier_test.go` — updated fixtures and added cases for v1
  patch targets, wrong lane, wrong entry, `./tui` export, TUI `oc-plugin`
  member, missing `tui.js`/declaration pruning.
- `.parallel-implement/option-a-native-implementation/DEFECTS.md` — updated
  V1/V4, added V6/V7/V8 (see below).

## 7. Removed

- v1 `dist/` (every top-level `dist/` child except `v2`), including
  `dist/index.js` and the v1 transformers chunks.
- `src/` (all `.ts`/`.tsx`/`.mjs` sources).
- `index.js` (root), `tui.js`.
- `exports["./tui"]` and the `tui` member of `oc-plugin`.
- All `.d.ts` and `.d.ts.map` under `dist/v2` (type-only; also removes the
  `dist/v2/tui/` declarations).
- The 6 v1 patch targets from `pin.json`.

## 8. Remaining / new defects

Classified in `DEFECTS.md`:

- **High:** none new.
- **Medium:** none new. (V1 size is now fixed/superseded at ~55.4 MiB.)
- **Low:**
  - **V6** — adjusted `package.json` keeps upstream dev/peer dependencies and
    scripts that mention TUI/src, and `dist/v2/server.js` embeds a stale copy
    of upstream `package.json` metadata. Not read by OpenCode's entry
    resolution; cosmetic.
  - **V7** — `.d.ts`/`.d.ts.map` are pruned, so the `types` field is gone;
    TypeScript consumers lose declarations (runtime unaffected).
  - **V8** — the real-load proof is a manual `bwrap` capture, not a Bazel test.
    Repro: §2. Fix: add a `sh_test` that greps a debug log for the
    `dist/v2/server.js` entrypoint and the absence of a magic-context load
    failure.

## 9. Assumptions / risks

- Entry resolution depends on OpenCode reading `exports["."]`/`main` from the
  on-disk manifest. Both are set to `dist/v2/server.js`; if a future host only
  honours the conventional `server.js` path, a root shim would be needed (not
  required by 2.4.5).
- `dist/v2` is still self-contained after pruning (verified: 0 runtime imports
  escape to parent `dist/`).
- The real-load run deliberately clears the environment: the host's
  `OPENCODE_CONFIG_CONTENT` otherwise injects host plugin paths/MCP servers.
  The image's own env (`HOME`, `XDG_CONFIG_HOME`,
  `MAGIC_CONTEXT_STORAGE_DIR`, `ORT_DISABLE_TELEMETRY`) is sufficient.
- The v2 server was exercised through discovery, import, and `setup` (storage
  creation). Full embedding via the plugin's own session path was not run
  because it needs remote services; ORT q8 was exercised directly (lens [1,16,384]).
- Patch anchors are version-specific (`0.49.125`); a plugin bump must update the
  v2 targets/anchors/replacements or the build fails loudly.
