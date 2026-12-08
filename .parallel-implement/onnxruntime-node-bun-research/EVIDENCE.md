# Evidence log — onnxruntime-node / Bun / deployed arm64 image

Date: 2026-12-08. Repo: `/var/lib/opencode/dev/harness` (read-only; no build files
modified). All experiments in `/tmp`.

## 1. Environment

```
$ uname -m                     # aarch64
$ ldd --version | head -1      # ldd (Debian GLIBC 2.43-7) 2.43
$ bun --version                # 1.4.4
$ node --version               # v24.21.0
$ npm --version                # 12.2.0
$ cat /etc/os-release          # Debian GNU/Linux forky/sid
```

Bun runtime introspection:

```
$ bun -e 'console.log(JSON.stringify({bun:Bun.version,node:process.version,napi:process.versions.napi,modules:process.versions.modules}))'
{"bun":"1.4.4","node":"v26.3.0","napi":"10","modules":"147"}

$ bun -e "const r=process.report.getReport(); console.log(r.header.glibcVersionRuntime)"
2.43
```

## 2. Repository artifacts (opencode pin + rootfs)

`third_party/opencode/pin.json`:

```
version: 2.4.5
asset:   opencode-linux-arm64.tar.gz
sha256:  d9728b00903624972871c9c19d5c66a1851f8499d532c93666acf5a465454a5e
binary_sha256: 13b0607f3bf1f062866a84e657d8654e82c534c3e0c45cb39e5f72858e607a4e
```

Pinned binary:

```
$ file <bazel external>/opencode
ELF 64-bit LSB executable, ARM aarch64, dynamically linked,
interpreter /lib/ld-linux-aarch64.so.1, for GNU/Linux 3.7.0, not stripped

$ readelf -d <binary> | grep NEEDED
libc.so.6, ld-linux-aarch64.so.1, libpthread.so.0, libdl.so.2, libm.so.6

$ strings <binary> | grep -oE 'Bun v?1\.[0-9]+\.[0-9]+' | head -2
Bun v1.4.4
Bun v1.4.4

$ <binary> --version
opencode v2.4.5
```

Built rootfs (`bazel-bin/core/opencode_rootfs.tar.gz`):

```
$ tar tzf bazel-bin/core/opencode_rootfs.tar.gz | grep -E '^lib/|^usr/lib/|ld-' | head
# (no output)

$ tar tvzf ... | grep -E 'bin/opencode|bin/entrypoint'
-r-xr-xr-x 0/0     53952  bin/entrypoint
-r-xr-xr-x 0/0 265931768  bin/opencode

$ sha256sum <extracted bin/opencode>
13b0607f3bf1f062866a84e657d8654e82c534c3e0c45cb39e5f72858e607a4e
# = pin.json binary_sha256 (the glibc asset)
```

**Exec test in a chroot-like namespace (no host /lib):**

```
$ T=$(mktemp -d); tar xzf bazel-bin/core/opencode_rootfs.tar.gz -C "$T"
$ ls "$T/lib" "$T/usr/lib"
ls: cannot access '.../lib': No such file or directory
ls: cannot access '.../usr/lib': No such file or directory

$ bwrap --bind "$T" / --dev /dev --proc /proc --chdir / /bin/opencode --version
bwrap: execvp /bin/opencode: No such file or directory
```

Control: the same binary runs on the host because the host provides
`/lib/ld-linux-aarch64.so.1` (Debian).

## 3. Upstream OpenCode v2.4.5 assets

```
$ curl -s https://api.github.com/repos/anomalyco/opencode/releases/tags/v2.4.5 \
  | jq -r '.assets[] | .name + "  " + (.size|tostring)'
...
opencode-linux-arm64-musl.tar.gz  130131124
opencode-linux-arm64.tar.gz       131209032
...

$ curl -sL .../v2.4.5/SHA256SUMS | grep linux-arm64
77e69cecf73860933f9b6ef2f5950fb93c54a81ab8fa85908ca01f5167db9af5  opencode-linux-arm64-musl.tar.gz
d9728b00903624972871c9c19d5c66a1851f8499d532c93666acf5a465454a5e  opencode-linux-arm64.tar.gz
```

Musl asset inspected:

```
$ file opencode            # (musl asset)
ELF 64-bit LSB executable, ARM aarch64, dynamically linked,
interpreter /lib/ld-musl-aarch64.so.1

$ readelf -d opencode | grep NEEDED
libstdc++.so.6
libc.musl-aarch64.so.1

$ strings opencode | grep -oE 'Bun v1\.4\.[0-9]+' | head -1
Bun v1.4.4
```

Musl asset execution in an Alpine 3.21 aarch64 rootfs (unprivileged `bwrap`):

```
$ bwrap --bind /tmp/alpine / --dev /dev --proc /proc --bind /tmp/ocmusl /oc \
        --chdir / /oc/opencode --version
# before adding libstdc++/libgcc: relocation errors
# after extracting Alpine libstdc++-14.2.0-r4.apk + libgcc-14.2.0-r4.apk:
timestamp=... message="cli starting" version=2.4.5 ...
opencode v2.4.5
```

`BUN_BE_BUN=1` (the plugin's subprocess re-exec mode) also works:

```
$ bwrap ... /usr/bin/env BUN_BE_BUN=1 /oc/opencode -e "console.log('be-bun', process.versions.bun, typeof require('worker_threads').Worker)"
be-bun 1.4.4 function
```

## 4. onnxruntime-node package inspection

```
$ npm install onnxruntime-node@1.30.0     # /tmp/ort-probe.yht4
$ du -sb node_modules/onnxruntime-node
301068136
$ ls -l node_modules/onnxruntime-node/bin/napi-v6/linux/arm64/
-rw-rw-r-- 25135496 libonnxruntime.so.1
-rw-rw-r--   394648 onnxruntime_binding.node
```

`package.json`: `binary.napi_versions = [6]`; no `engines`; `os` = win32/darwin/linux.

`dist/binding.js`:

```js
const worker_threads_1 = require("worker_threads");
const onnxruntime_common_1 = require("onnxruntime-common");
exports.binding = require(`../bin/napi-v6/${process.platform}/${process.arch}/onnxruntime_binding.node`);
```

Runtime `dist/*.js` require set: `./backend`, `./binding`, `./version`,
`onnxruntime-common`, `worker_threads` (no fs/path/os).

ELF dependency + symbol floors:

```
$ readelf -d onnxruntime_binding.node | grep NEEDED
libonnxruntime.so.1, libstdc++.so.6, libm.so.6, libgcc_s.so.1, libc.so.6, ld-linux-aarch64.so.1
RUNPATH $ORIGIN/

$ readelf -d libonnxruntime.so.1 | grep NEEDED
libdl.so.2, librt.so.1, libpthread.so.0, libstdc++.so.6, libm.so.6,
libgcc_s.so.1, libc.so.6, ld-linux-aarch64.so.1
SONAME libonnxruntime.so.1 ; RUNPATH $ORIGIN

$ readelf --version-info libonnxruntime.so.1 | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1
GLIBC_2.28
$ readelf --version-info onnxruntime_binding.node | grep -oE 'GLIBCXX_[0-9.]+' | sort -Vu | tail -1
GLIBCXX_3.4.21
```

Upstream README (`js/node/README.md`): "ONNXRuntime works on Node.js v16.x+
(recommend v20.x+) or Electron v15.x+ (recommend v28.x+)." Linux arm64 CPU
prebuilt is listed as supported.

## 5. Node + Bun load / inference (glibc arm64)

Load:

```
$ node t.cjs
ort loaded, version 1.30.0 runtime node v24.21.0
backends [{"name":"cpu","bundled":true}]

$ bun t.cjs
ort loaded, version 1.30.0 runtime node v26.3.0
backends [{"name":"cpu","bundled":true}]
```

Real inference (q8 MiniLM, `/var/tmp/mc_cache_q8/.../model_quantized.onnx`):

```
Node: loaded session in 113 ms; inputs=[input_ids, attention_mask, token_type_ids];
      ran in 7 ms; out dims [1,16,384] float32
Bun : loaded session in  63 ms; ran in 5 ms; out dims [1,16,384] float32
```

`worker_threads`:

```
Bun : main got {ok:true, dims:[1,16,384], ver:"1.30.0", node:"v26.3.0"}; worker exit 0
Node: main got {ok:true, dims:[1,16,384], ver:"1.30.0", node:"v24.21.0"}; worker exit 0
```

Teardown stress (create session, run, exit), Bun 1.4.4:

```
immediate process.exit x30 : failures=0/30
natural exit x30           : failures=0/30
```

transformers.js end-to-end:

```
# @huggingface/transformers 4.3.0 + onnxruntime-node 1.30.0 (top-level), fp32
Bun 1.4.4: {"model_load_ms":334,"infer_ms":17,"dims":[2,384],
            "first3":[-0.034477248787879944,0.031023159623146057,0.006734953261911869]}
Node 24  : (3.7.5/1.21.0 run, same model, values match to float noise:
            -0.034477267…, 0.031023263…, 0.006734996…)
```

## 6. musl failure (definitive)

musl Bun 1.4.4 (`/var/tmp/buntest/bun-linux-aarch64-musl/bun`) inside Alpine
3.21 aarch64 + `libstdc++`/`libgcc`, binding the package tree:

```
$ bwrap --bind /tmp/alpine / --dev /dev --proc /proc --bind /tmp/ort-probe /work \
        --chdir /work /bin/bun -e "try{require('onnxruntime-node')}catch(e){console.log(JSON.stringify({code:e.code,name:e.name,msg:e.message}))}"
{"code":"ERR_DLOPEN_FAILED","name":"Error","msg":"/work/node_modules/onnxruntime-node/bin/napi-v6/linux/arm64/onnxruntime_binding.node is linked against glibc (DT_NEEDED libm.so.6), but this Bun build uses musl. glibc-targeted native addons cannot be loaded on Alpine/musl even with gcompat. Use a glibc-based image (e.g. oven/bun:debian) or install a musl build of this addon."}
```

musl loader directly on the addon:

```
$ /path/ld-musl-aarch64.so.1 onnxruntime_binding.node
Error loading shared library libstdc++.so.6: No such file or directory (needed by ...)
Error loading shared library libgcc_s.so.1: No such file or directory (needed by ...)
$ /path/ld-musl-aarch64.so.1 libonnxruntime.so.1
Error relocating ...: _ZdaPvm: symbol not found
```

## 7. Performance (Bun 1.4.4, arm64, q8 MiniLM, 2 threads)

```
seq 128: native 8.5 ms  | wasm 41 ms    (4.8x)
seq 256: native 19.2 ms | wasm 85 ms    (4.4x)
seq 512: native 48.4 ms | wasm 179 ms   (3.7x)
seq 16 : native ~5–7 ms | wasm 6.8 ms   (~1x; fixed overhead dominates)

model load: native 51–77 ms | wasm 205–613 ms
```

## 8. Plugin (`@cortexkit/opencode-magic-context@0.49.125`) code facts

Extracted from `npm pack` (`/tmp/mcpack.MZnH/package`):

- `index-r3f85n7y.js:6900` schema text: `auto` uses native under Node, WASM under
  Bun before 1.4.0 "where Bun's NAPI teardown race can panic on quit; native is
  restored automatically on Bun 1.4.0+".
- `index-5j3spfvd.js:1172` `BUN_NAPI_TEARDOWN_FIX_VERSION = [1, 4, 0]`;
  `bunHasNapiTeardownFix(version)` parses `process.versions.bun`.
- `index-5j3spfvd.js:1186` `resolveLocalEmbeddingRuntime`: Electron → wasm;
  Bun without teardown fix → wasm; else native.
- `index-5j3spfvd.js:1195` `resolveLocalEmbeddingWorkerRuntime`: explicit
  `native` is downgraded to wasm on Bun < 1.4.0.
- `embedding-worker.js:29`: warning "native embedding worker teardown is unsafe
  on this Bun version; using WASM. Upgrade the host to Bun >=1.4.0…".
- `index-5j3spfvd.js:897` `compiledBun = process.versions.bun &&
  globalThis.Bun?.isStandaloneExecutable`; when true it `fork()`s
  `embedding-worker-process.js` with `BUN_BE_BUN=1`, `ORT_DISABLE_TELEMETRY=1`.
- `index-5j3spfvd.js:1465` `isNativeRuntimeMissingError`: accepts
  `code === "ERR_DLOPEN_FAILED"` when the message contains "onnxruntime", and
  module-not-found/resolve errors mentioning `onnxruntime-node`.
- `index-5j3spfvd.js:532` fingerprint:
  `transformers@4.3.0;onnxruntime-node@1.30.0;onnxruntime-web@1.26.0-dev.20260416-b7804b056c`.
- `index-5j3spfvd.js:1350` `likelyMuslHint()` uses
  `process.report.getReport().header.glibcVersionRuntime`; verified present on
  glibc Bun (`2.43`) and `undefined` on musl Bun.

## 9. Bun / ONNX upstream references

- Bun Node-API docs — <https://bun.com/docs/runtime/node-api>:
  "most existing Node-API extensions work with Bun out of the box"; `require()`
  `.node`; `process.dlopen`; libuv 1.51 subset.
- Bun issue #158 — Node-API tracking: js-native-api 100%, node-api 47.7%;
  known gaps async_hooks, `uv_*`, worker-terminate finalization.
- Bun issue #28792 — 1.4 breaking changes: 1.4.0 released 2026-08-19; Node
  compat target 26.3.0; NODE_MODULE_VERSION 147; NAPI_VERSION 10.
- Bun issue #30431 — onnxruntime-node crashes on Bun 1.3.13, fixed in 1.4.0.
- Bun PR #30291 — merged 2026-07-08; clears pending exceptions between NAPI
  finalizers; names `@huggingface/transformers`/`onnxruntime-node`.
- Bun source `src/runtime/napi/js_native_api.h` — `#define NAPI_VERSION 10`.
- ONNX Runtime Node.js README — Node 16+/Electron 15+.

## 10. Reproduction paths (ephemeral)

| What | Path |
|---|---|
| onnxruntime-node 1.30.0 + Node/Bun probes + transformers 3.7.5 | `/tmp/ort-probe.yht4` |
| plugin tarball extraction | `/tmp/mcpack.MZnH/package` |
| OpenCode glibc rootfs extraction | `/tmp/ocrootfs.htYV` |
| OpenCode musl asset extraction | `/tmp/ocmusl.LUG8/opencode` |
| Alpine 3.21 aarch64 rootfs (+musl Bun, libstdc++, libgcc) | `/tmp/alpine.496m` |
| transformers 4.3.0 + ORT 1.30.0 | `/tmp/tf4.3gkS` |
| musl Bun 1.4.4 binary | `/var/tmp/buntest/bun-linux-aarch64-musl/bun` |
| musl loader reference | `/var/lib/opencode/dev/shirley-asm/third_party/musl/lib/ld-musl-aarch64.so.1` |

All commands are reproducible from a clean `/tmp`; the installed package and
downloaded assets are reconstructible from npm/GitHub with the SHAs above.
