# onnxruntime-node under Bun, and on the deployed linux/arm64 image

Research date: 2026-12-08. Host: Debian forky/sid, aarch64, glibc 2.43, Bun 1.4.4,
Node v24.21.0. All experiments use `/tmp`; no repository build files were modified.

---

## 0. Direct answer

**Bun can load and use `onnxruntime-node` directly, in-process, on glibc — Node.js
is not required.** `onnxruntime-node@1.30.0` is a Node-API (NAPI v6, ABI-stable)
addon with a thin CommonJS wrapper that only needs `node:worker_threads` plus
`onnxruntime-common`. On this host, Bun 1.4.4 loaded it, created sessions, ran real
MiniLM inference in-process, ran it inside `worker_threads`, and exited cleanly
30/30 times. transformers.js 4.3.0 + `onnxruntime-node@1.30.0` produced the same
384-dim vectors under Bun and Node.

**It cannot, however, load in the deployed static-musl linux/arm64 image.** The
only published linux/arm64 prebuilt is glibc-linked (`GLIBC_2.28`,
`GLIBCXX_3.4.21`); Bun on musl rejects it with `ERR_DLOPEN_FAILED` ("glibc-targeted
native addons cannot be loaded on Alpine/musl even with gcompat"). WASM is the
only usable inference path there unless the image gains a glibc userland or a
glibc sidecar.

**A second, independent and more fundamental defect exists:** the checked-in
`third_party/opencode` pin is the **glibc** OpenCode asset, but the rootfs contains
no `/lib` at all. The image as built cannot `execve("/bin/opencode")` (missing
`/lib/ld-linux-aarch64.so.1`). Upstream publishes a **musl** asset for the same
release; either the pin or the rootfs is wrong. See §4 and DEFECTS D01/D02.

**Verdict phrase:** Bun-direct: **yes on glibc (Bun ≥ 1.4.0 recommended), no on musl**.
Node required: **no** (only a Node-API-compatible runtime + glibc).

---

## 1. What `onnxruntime-node` actually requires

Measured from the installed `onnxruntime-node@1.30.0` package (`npm install` on
linux/arm64) and the upstream README.

### 1.1 Binary model

| Item | Value |
|---|---|
| npm version | `1.30.0` |
| Addon type | Node-API (NAPI) **v6** (ABI-stable; `package.json -> binary.napi_versions = [6]`) |
| Runtime JS deps | `onnxruntime-common` only; `require("worker_threads")` in `dist/binding.js`; no `fs`/`path`/`os`/`node:module` in the runtime `dist/*.js` (those appear only in the install script) |
| Loader | `dist/binding.js`: ``require(`../bin/napi-v6/${process.platform}/${process.arch}/onnxruntime_binding.node`)`` — a plain relative `require`, resolved by the host runtime. No `node-gyp-build`/`bindings` package. |
| Files used on linux/arm64 | `bin/napi-v6/linux/arm64/onnxruntime_binding.node` (394,648 B) + `bin/napi-v6/linux/arm64/libonnxruntime.so.1` (25,135,496 B), `RUNPATH=$ORIGIN` |
| Full npm package | 301,068,136 B (288 MiB on disk); contains win32/darwin/linux x64+arm64 slices. Only ~25 MiB is needed for linux/arm64. |
| Documented runtime | Node.js v16.x+ (recommend v20.x+) or Electron v15.x+ (recommend v28.x+). Bun/Deno are not named. |

### 1.2 Native dependencies (linux/arm64 prebuilt)

`readelf -d` on the ARM64 slice:

`onnxruntime_binding.node` NEEDED:
`libonnxruntime.so.1`, `libstdc++.so.6`, `libm.so.6`, `libgcc_s.so.1`,
`libc.so.6`, `ld-linux-aarch64.so.1`; `RUNPATH=$ORIGIN/`.

`libonnxruntime.so.1` NEEDED:
`libdl.so.2`, `librt.so.1`, `libpthread.so.0`, `libstdc++.so.6`, `libm.so.6`,
`libgcc_s.so.1`, `libc.so.6`, `ld-linux-aarch64.so.1`; `SONAME=libonnxruntime.so.1`.

Symbol-version floor:
- `libonnxruntime.so.1`: `GLIBC_2.17`, `GLIBC_2.25`, `GLIBC_2.27`, **`GLIBC_2.28`** (max)
- `onnxruntime_binding.node`: `GLIBC_2.17`, **`GLIBCXX_3.4.21`**, `CXXABI_1.3.9`

So the minimum glibc userland is **glibc ≥ 2.28** (Debian 10+, Ubuntu 20.04+,
RHEL 8+) with **libstdc++ providing GLIBCXX_3.4.21** (GCC ≥ 5) and `libgcc_s.so.1`.

### 1.3 Failure modes on musl / Alpine

musl's loader does not satisfy `DT_NEEDED libc.so.6`, and there is no musl
prebuilt. Directly invoking the musl loader on the addon gives
`Error loading shared library libstdc++.so.6` / `libgcc_s.so.1`, then
`symbol not found` relocations. Under a real musl Bun 1.4.4 the `require()`
fails cleanly with:

```json
{"code":"ERR_DLOPEN_FAILED","name":"Error","msg":".../onnxruntime_binding.node is linked against glibc (DT_NEEDED libm.so.6), but this Bun build uses musl. glibc-targeted native addons cannot be loaded on Alpine/musl even with gcompat. Use a glibc-based image (e.g. oven/bun:debian) or install a musl build of this addon."}
```

`gcompat` does **not** help (Bun says so explicitly; glibc symbol versions and
`libstdc++`/`libgcc_s` are also missing).

---

## 2. Bun compatibility — the core question

### 2.1 Bun's Node-API support

- Bun implements Node-API from scratch: *"most existing Node-API extensions work
  with Bun out of the box"*; `.node` files can be `require()`d and
  `process.dlopen()` is supported (Bun docs, Node-API page, accessed 2026-12-08).
- Bun exports a subset of libuv 1.51 symbols for addons; unknown libuv calls
  crash (Bun docs + tracking issue #18546). `onnxruntime-node` does not appear to
  call libuv.
- Bun 1.4.4 reports `process.versions.napi = "10"`, `NODE_MODULE_VERSION = 147`,
  `process.version = "v26.3.0"` (Node compatibility target bumped to 26.3.0 in
  1.4.0, issue #28792). NAPI v6 addons are unaffected by the V8 ABI bump.
- Bun's own Node-API test status (issue #158): `js-native-api` 53/53 (100%),
  `node-api` 21/44 (47.7%); remaining todos are `async_hooks`, `uv_*`
  loop/threadpool semantics, worker-terminate finalization, fatal-error
  reporting. None of those are on `onnxruntime-node`'s hot path.

### 2.2 Empirical results (this host, arm64 glibc 2.43)

| Test | Node v24.21.0 | Bun 1.4.4 |
|---|---|---|
| `require("onnxruntime-node")` | OK, 1.30.0 | OK, 1.30.0 |
| `listSupportedBackends()` | `cpu` | `cpu` |
| `InferenceSession.create` (q8 MiniLM) | OK (113 ms) | OK (63 ms) |
| Real `session.run` (1×16 int64) | OK, `[1,16,384]` float32, 7 ms | OK, `[1,16,384]`, 5 ms |
| Session in `worker_threads` | OK | OK |
| 30× create+run+`process.exit(0)` | — | 0 failures |
| 30× create+run+natural exit | — | 0 failures |
| transformers.js 4.3.0 + ORT 1.30.0 end-to-end | OK (fp32, 16 ms) | OK (fp32, 17 ms), same vectors |
| musl Bun 1.4.4 (`require`) | — | **`ERR_DLOPEN_FAILED`** |

So Bun hosts it in-process; no Node subprocess or separate runtime is needed on
glibc.

### 2.3 The Bun < 1.4.0 teardown bug (the plugin author's claim)

The claim is **verified**:

- Bun issue **#30431** (opened 2026-05-09): `onnxruntime-node` under `bun test`
  crashed on shutdown on macOS ("A C++ exception occurred") and during execution
  on Linux x64 (`Segmentation fault at address 0x1A`, SIGILL); Bun **1.2.23**
  was fine, **1.3.13** failed.
- Root causes fixed by #29981 (Linux re-entrant `napi_module_register`) and
  **PR #30291** "napi: clear pending exceptions between finalizers during env
  cleanup", **merged 2026-07-08**. The PR explicitly lists
  `@huggingface/transformers` / `onnxruntime-node` teardown reports.
- Maintainer verification on 2026-07-24: "`bun test` with onnxruntime-node now
  loads the native module and initializes ONNX inference sessions cleanly … EXIT: 0"
  on `1.4.0`.
- `@cortexkit/opencode-magic-context@0.49.125` gates on exactly this:
  `BUN_NAPI_TEARDOWN_FIX_VERSION = [1,4,0]`; `auto` → WASM on Bun < 1.4.0,
  native on Bun ≥ 1.4.0; even explicit `native` is downgraded in the embedding
  worker on Bun < 1.4.0. Our 60 clean exits on 1.4.4 agree.

**Caveat:** the fix is "no known failure on 1.4.x", not a proof for every
addon/every platform. Bun's own `worker-terminate finalization` remains a known
parity gap (issue #158), which is why the plugin also isolates native inference in
a subprocess when the host is a compiled Bun binary.

### 2.4 Version embedded in the deployed OpenCode

`third_party/opencode/pin.json` pins OpenCode **2.4.5**. The glibc binary reports
`opencode v2.4.5`, `Bun v1.4.4 (38afee6c8)` (strings and runtime). The widely
quoted SBOM claim of **Bun 1.4.5 is incorrect for this binary** — it is 1.4.4
(still ≥ 1.4.0, so native would be selected on a glibc host).

---

## 3. "Requires Node.js" vs "requires Node-API"

| Question | Answer |
|---|---|
| Does it need the `node` executable? | **No.** It needs a runtime that implements Node-API v6 and the small JS surface (`require`, `worker_threads`). Node is the reference implementation. |
| Does it need V8 / `NODE_MODULE_VERSION`? | **No.** NAPI is ABI-stable across V8 versions; only V8-ABI addons need rebuilds. Bun's 1.4 NODE_MODULE_VERSION bump does not affect it. |
| Could Deno host it? | **Unverified.** Deno has partial/experimental Node-API support; it is not a documented target and was not tested here. Treat as unsupported pending verification. |
| Could Electron host it? | **Yes.** Official README lists Electron v15+ (recommend v28+). Electron is glibc on Linux. |
| Could Bun host it? | **Yes on glibc, Bun ≥ 1.4.0.** No on musl. |

So "requires Node.js" should be read as "requires Node-API", not "requires the
Node.js binary".

---

## 4. The deployed target (linux/arm64 static-musl OCI image)

### 4.1 What the repository actually builds

`core/BUILD.bazel`: `oci_image(name="opencode_image", architecture="arm64",
os="linux", tars=[":opencode_rootfs"])` with **no `base`** (scratch). The rootfs
tar contains `bin/opencode`, `bin/entrypoint`, busybox/bash/git/jq/yq/etc., and
**no `/lib` or `/usr/lib`**. `.bazelrc` targets `//platforms:linux_aarch64_musl`.

Inspecting the built artifact `bazel-bin/core/opencode_rootfs.tar.gz`:

- `bin/opencode` SHA-256 `13b0607f…07a4e` = the pinned **glibc** asset
  (`opencode-linux-arm64.tar.gz`, upstream SHA-256 `d9728b00…4a5e`).
- `bin/opencode` `PT_INTERP = /lib/ld-linux-aarch64.so.1`; NEEDED `libc.so.6`,
  `libpthread.so.0`, `libdl.so.2`, `libm.so.6`.
- The tar has **zero** loader/libc entries.

Running the extracted rootfs under a user namespace:

```
$ bwrap --bind /tmp/ocrootfs / --dev /dev --proc /proc -- /bin/opencode --version
bwrap: execvp /bin/opencode: No such file or directory
```

That is the kernel/`execvp` reporting the missing ELF interpreter. **The image as
built cannot start OpenCode at all**, independent of ONNX.

### 4.2 Upstream offers a musl asset — the pin is wrong for this target

GitHub release `anomalyco/opencode v2.4.5` includes:

| Asset | Size | SHA-256 |
|---|---|---|
| `opencode-linux-arm64.tar.gz` (current pin) | 131,209,032 | `d9728b…4a5e` |
| `opencode-linux-arm64-musl.tar.gz` | 130,131,124 | `77e69cec…db9af5` |

The musl asset's binary is `ELF … interpreter /lib/ld-musl-aarch64.so.1`, NEEDED
`libstdc++.so.6` + `libc.musl-aarch64.so.1`, and embeds Bun 1.4.4. It ran
successfully in an Alpine 3.21 aarch64 userland once `libstdc++` and `libgcc`
were present; `BUN_BE_BUN=1 <opencode> -e …` also works (this is the plugin's
subprocess escape hatch).

**Consequence:** even after switching to the musl asset, the rootfs must ship the
musl loader `/lib/ld-musl-aarch64.so.1`, `libstdc++.so.6`, `libgcc_s.so.1` (and
musl libc). It currently ships none.

### 4.3 Can the native addon ever load there?

On a *correct* musl build of the image (musl OpenCode + musl loader/libs), the
answer is still **no**: the glibc-only ORT prebuilt fails with `ERR_DLOPEN_FAILED`
(verified under musl Bun 1.4.4). The plugin catches that specific error class and
falls back to WASM (`isNativeRuntimeMissingError` accepts
`code === "ERR_DLOPEN_FAILED"` with "onnxruntime" in the message), so embeddings
degrade to WASM rather than disabling — but native is impossible.

The prior conclusion is therefore **confirmed**: on this static-musl arm64 image,
WASM is the only usable inference path.

---

## 5. Compatibility matrix

`✔` tested here; `~` documented/expected; `✘` unsupported; `?` unverified.

| Runtime | glibc aarch64 | musl aarch64 | Notes |
|---|---|---|---|
| Node 24.21 | ✔ | ✘ (no official musl Node; glibc addon cannot load) | Reference implementation; Node ≥ 16 per README. |
| Bun 1.4.4 | ✔ (load, session, run, worker, 60 clean exits) | ✘ `ERR_DLOPEN_FAILED` (tested) | ≥ 1.4.0 needed to avoid NAPI teardown crashes. |
| Bun < 1.4.0 | ~ loads, teardown crash risk | ✘ | #30431; plugin forces WASM. |
| Deno | ? | ? | Partial Node-API; not a documented target; not tested. |
| Electron 28+ | ~ | ✘ | Officially supported by ONNX Runtime. |
| Node 16/18/20/22 | ~ | ✘ | NAPI v6; README floor. |

Architectures: linux **arm64** prebuilt exists (the deployed case). linux x64,
win32 x64/arm64, darwin arm64 also ship. No musl slice on any platform.

---

## 6. Options for the deployed target

Size deltas are incremental over the current rootfs.

| Option | What it means | Native? | Est. size delta | Effort | Assessment |
|---|---|---|---|---|---|
| **A. glibc in-process** | Pin the glibc OpenCode asset and add glibc (`ld-linux-aarch64.so.1`, `libc.so.6`, `libm`, `libpthread`, `libdl`); vendor the 25 MiB arm64 ORT slice. Bun 1.4.4 hosts ORT in-process (tested). | Yes | ~28–32 MB (glibc ~3 MB + ORT 25 MB); OpenCode binary already 254 MiB | 1–2 days | **Simplest working native path**, but abandons "static-musl". The glibc OpenCode binary needs only glibc ≥ 2.17, so a Debian-slim-style base or a vendored glibc set suffices. |
| **B. Node subprocess for embeddings** | Ship a glibc Node + glibc loader + ORT inside the musl image; IPC to the plugin. | Yes | ~110 MB (Node) + 25 MB + glibc | 3–5 days | Does **not** avoid glibc; adds a second runtime and lifecycle code. Weak. |
| **C. glibc sidecar/service** | Separate OCI image (`oven/bun:debian` / `node:slim`) exposes embeddings over HTTP/unix socket; musl main image stays musl. | Yes | 0 in main image; ~150–300 MB sidecar | 3–7 days + ops | **Best native option if static-musl is a hard requirement.** Isolates native crashes; needs orchestration, auth, network policy, health checks. |
| **D. Stay WASM** | Remote/trimmed `onnxruntime-web` (~13 MB wasm) as today. | No | 0 (already shipped) | 0–0.5 day | **Recommended for the current target.** ~3.7–4.8× slower inference, but zero glibc/ABI risk and smallest image. |
| **E. Build ORT for musl** | Compile onnxruntime + Node binding against musl; produce a musl `.node`. | Yes | +25 MB + musl libstdc++ | 3–6 weeks + ongoing | Upstream publishes no musl build; high maintenance, not justified for one plugin. |

### Performance (measured, this host, q8 all-MiniLM-L6-v2, Bun 1.4.4, 2 threads)

| Sequence length | Native avg | WASM avg | Native speedup |
|---|---|---|---|
| 16 | ~5–7 ms | ~6.8 ms | ~1.0–1.4× (too small to matter) |
| 128 | 8.5 ms | 41 ms | **4.8×** |
| 256 | 19.2 ms | 85 ms | **4.4×** |
| 512 | 48.4 ms | 179 ms | **3.7×** |

Model load: native 51–77 ms vs WASM 205–613 ms. This corroborates the prior
2.7–4.1× estimate; on realistic chunk sizes the gap is ~4×. Load time is ~4–8×.

---

## 7. Recommendation

1. **Fix the runtime packaging first (Critical, orthogonal to ONNX).** The image
   cannot exec OpenCode. Either pin `opencode-linux-arm64-musl.tar.gz`
   (`77e69cec…`) and vendor `/lib/ld-musl-aarch64.so.1` + `libc.musl-aarch64.so.1`
   + `libstdc++.so.6` + `libgcc_s.so.1`, **or** pin the glibc asset and vendor
   glibc. Add an image smoke test that runs `/bin/opencode --version`.
2. **For this static-musl target, stay on WASM (Option D).** It is the only
   supported path today, it is already implemented, and native is impossible
   without a glibc userland.
3. **If native parity is required**, prefer **Option C (glibc sidecar)** to keep
   the main image static-musl and isolate native teardown risk; **Option A** is
   acceptable and simpler if the "static-musl" constraint can be dropped. Avoid
   **B** (still needs glibc, more moving parts) and **E** (unsustainable).
4. When on a glibc host, let the plugin's `auto` select native (Bun 1.4.4 ≥ 1.4.0),
   set `ORT_DISABLE_TELEMETRY=1`, vendor only the 25 MiB arm64 slice, and set
   `intraOpNumThreads` to the container CPU quota.

---

## 8. Risks / gotchas

1. **NAPI teardown race.** Bun < 1.4.0 can panic/segfault on exit with
   `onnxruntime-node` (#30431). Fixed by #29981 + #30291 in 1.4.0. The plugin
   gates on `[1,4,0]`. Residual risk: Bun's `worker-terminate finalization`
   parity is still listed as a known gap.
2. **libc is the hard wall.** The prebuilt is glibc-only; `gcompat` does not
   work. glibc ≥ 2.28 + `GLIBCXX_3.4.21` + `libgcc_s` are mandatory.
3. **The deployed image does not currently start.** Glibc OpenCode asset + no
   glibc loader; and the musl asset would still need loader/libstdc++/libgcc.
4. **Bun version drift.** OpenCode 2.4.5 embeds Bun **1.4.4**, not 1.4.5 as an
   SBOM reportedly says. Keep the gate at ≥ 1.4.0 and re-test on upgrades.
5. **Thread oversubscription.** ORT defaults to all cores; in a CPU-quota
   container this thrashes. Set `intraOpNumThreads` (the plugin lets the session
   env/options do this; verify).
6. **Eager require.** transformers.js imports `onnxruntime-node` at module scope;
   on musl the import throws. The plugin patches this to optional and matches
   `ERR_DLOPEN_FAILED`; a differently-worded loader error could bypass the
   fallback — keep the matcher broad.
7. **Compiled-Bun subprocess.** Because OpenCode is a standalone Bun executable,
   the plugin forks a child with `BUN_BE_BUN=1`. Verified working for the musl
   asset in Alpine; ensure the re-exec path and node_modules layout survive
   packaging.
8. **Size.** Full `onnxruntime-node` is 301 MB; vendor the 25 MiB arm64 slice and
   strip the rest.
9. **Packaging/licensing.** `libstdc++`/`libgcc_s` must be redistributed with
   their license notices if vendored.

---

## 9. Open questions

- Is `static-musl` a hard product constraint or an implementation choice? This
  decides A vs C vs D.
- Can the deployment run a second container/sidecar (Option C), or is a single
  image mandatory?
- What are the real embedding sequence lengths and CPU quota? The native/WASM gap
  grows with sequence length (up to ~5× at 128–256).
- Does the product need native at all, given WASM vectors are bit-comparable in
  quality (only latency differs)?
- Deno hosting: unverified; not recommended without a spike.

---

## 10. Sources

| # | Source | Version / date |
|---|---|---|
| 1 | ONNX Runtime Node.js binding README (`js/node/README.md`) | accessed 2026-12-08; Node 16+/Electron 15+ |
| 2 | npm `onnxruntime-node@1.30.0` package metadata, `dist/binding.js`, `package.json` | 1.30.0 |
| 3 | Bun docs, Node-API — <https://bun.com/docs/runtime/node-api> | accessed 2026-12-08 |
| 4 | Bun issue #158 "Implement Node-API in bun.js" (status/known gaps) | updated 2026-04-12 |
| 5 | Bun issue #28792 "List of breaking changes for 1.4" (1.4.0 released 2026-08-19; NAPI 10 / NODE_MODULE_VERSION 147) | 2026-08-20 |
| 6 | Bun issue #30431 "onnxruntime-node … crashes on shutdown / during execution" | created 2026-05-09, closed 2026-07-24 |
| 7 | Bun PR #30291 "napi: clear pending exceptions between finalizers during env cleanup" | merged 2026-07-08 |
| 8 | Bun source `src/runtime/napi/js_native_api.h` (`#define NAPI_VERSION 10`) | tag 6618e7f7 |
| 9 | OpenCode `anomalyco/opencode` release v2.4.5 assets + `SHA256SUMS` | 2026-12-08 |
| 10 | `@cortexkit/opencode-magic-context@0.49.125` tarball (`index-r3f85n7y.js`, `index-5j3spfvd.js`, `embedding-worker.js`) | 0.49.125 |
| 11 | Local binary inspection (`readelf`, `file`, `bwrap`, `tar`) | 2026-12-08 |
