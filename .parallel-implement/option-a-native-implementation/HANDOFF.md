# Handoff — Option A (glibc in-process, native ONNX for magic-context)

Repo: `/var/lib/opencode/dev/harness` (Bazel 9.3.3, bzlmod, linux/arm64).
Date: 2026-12-08. Read `REPORT.md` and `DEFECTS.md` in this directory first.

## Goal
Run the magic-context plugin's local embeddings on the **native** `onnxruntime-node`
backend (not WASM) in the `//core:opencode_image` linux/arm64 image. Option A keeps
the pinned **glibc** OpenCode asset, vendors a glibc userland + the ORT linux/arm64
slice, bundles the **q8** MiniLM model, and routes plugin storage to `/data`.

## Current state (verified)
- `bazel build //core:opencode_image` ✅
- `/bin/opencode --version` → `opencode v2.4.5` ✅ (run under `bwrap` on the composed rootfs)
- `onnxruntime-node@1.30.0` loads under Bun 1.4.4, creates a session, and runs real q8
  MiniLM inference: `last_hidden_state [1,16,384] float32` ✅
- Plugin `dist/index.js` imports: default object keys `["id","server","setup"]` ✅
- DNS works (`dns.lookup("huggingface.co")` → an IP) ✅ (after NSS/nsswitch fix)
- `./tools/verify.sh`: build ✅; **25/26 tests pass**; `//third_party:verify_cpython`
  fails (pre-existing, see D3) → exit 3.

What this means: the native path works end-to-end at the image level. Do **not**
re-litigate Bun-vs-Node: Bun hosts `onnxruntime-node` in-process on glibc (Bun ≥1.4.0);
Node is not required. On musl it is impossible (glibc-only prebuilt).

## What exists now
New third_party packages (all pass the verifier):
- `third_party/glibc-userland/` — Debian bookworm arm64 `libc6 2.36-9+deb12u14`,
  `libstdc++6 12.2.0-14+deb12u1`, `libgcc-s1 12.2.0-14+deb12u1` (sha256-pinned).
- `third_party/onnxruntime-node/` — `onnxruntime-node@1.30.0` + `onnxruntime-common@1.30.0`,
  pruned to `dist/`, `lib/`, `bin/napi-v6/linux/arm64/*`.
- `third_party/magic-context-model/` — q8 `Xenova/all-MiniLM-L6-v2` @
  `751bff37182d3f1213fa05d7196b954e230abad9` (4 files, per-file sha256).
- `third_party/opencode-magic-context/` — pinned committed `artifact.tar.gz`
  (9.44 MB, sha `50dcc2f6…9553`), P1/P2 patches applied at fetch time.

`MODULE.bazel` wires all four via `use_extension`/`use_repo`. `core/BUILD.bazel`:
- `opencode_rootfs` maps glibc libs + `etc/nsswitch.conf` + `/bin/opencode`.
- tars: `magic_context_{plugin,onnxruntime,model,config}_tar` added to `opencode_image`.
- config `/root/.config/cortexkit/magic-context.jsonc`:
  `provider=local`, `local_runtime=native`, `local_dtype=q8`, `auto_update=false`.
- env: `HOME=/root`, `MAGIC_CONTEXT_STORAGE_DIR=/data`, `ORT_DISABLE_TELEMETRY=1`.

Staged layout: `/root/.config/opencode/plugins/opencode-magic-context/` with `dist/`,
`package.json`, `models/Xenova/all-MiniLM-L6-v2/onnx/model_quantized.onnx`, and
`node_modules/{onnxruntime-node,onnxruntime-common,onnxruntime-web,ai-tokenizer,…}`.

## My changes this pass (on top of the interrupted run)
`core/BUILD.bazel` only:
- Added `librt.so.1`, `libresolv.so.2`, `libnss_{dns,files,compat}.so.2` to `opencode_rootfs`.
- Added `write_file(name="nsswitch_conf", …)` and mapped it to `etc/nsswitch.conf` (mode 0644).

Without `librt.so.1` the native addon fails with `ERR_DLOPEN_FAILED`; without
NSS/nsswitch, OpenCode cannot resolve DNS.

## Remaining work (priority order)
1. **D1 (High):** replace the pinned `artifact.tar.gz` with a real in-repo rebuild:
   add `third_party/bun` (glibc exec toolchain, Bun 1.4.4) + a `bun_build` rule +
   P1/P2 patches, reproduce the self-contained bundle from the npm tarball and the
   pinned runtime packages. Until then the plugin is reproducible-by-hash, not by build.
2. **D2 (Medium):** seed `/data/models` on first boot: symlink
   `/data/models/Xenova/all-MiniLM-L6-v2 -> <PLUGIN_ROOT>/models/...` and write
   `models/.pooling-metadata/<sha256("Xenova/all-MiniLM-L6-v2")>/resolution.json`
   (mean+normalize). Otherwise the first embedding's pooling preflight calls HF
   (`resolve/main`). Model weights themselves are local.
3. **D3 (High, pre-existing):** `verify_cpython` is red because a local change made
   `_render_build_file(binary, lib_dir)` a two-param renderer while the verifier only
   statically evaluates one-param `%` renderers. Either teach `third_party/verifier.go`
   to accept multiple params or rework the cpython renderer. This is unrelated to
   Option A but keeps `tools/verify.sh` red.
4. **D4:** repository rules shell out to host `tar`/`dpkg-deb`/`ar`; prefer Starlark
   extraction or document the host-tool prerequisite.
5. **D5:** decide runtime user/volume ownership (image runs as root; `/data` must be writable).
6. **D6:** cap ORT `intraOpNumThreads` to the cgroup CPU quota.
7. **D7:** add a Bazel `sh_test` that composes the rootfs + tars and runs
   `/bin/opencode --version` and an ORT load under `bwrap` (gate linux/aarch64).
8. **D8:** aggregate third-party license texts (glibc LGPL/GCC-exception, model Apache-2.0,
   plugin/ORT MIT) in one place; legal review of the model (no upstream LICENSE file).

## How to reproduce / verify
```sh
cd /var/lib/opencode/dev/harness
bazel build //core:opencode_image
./tools/verify.sh          # expect 25/26; verify_cpython fails (pre-existing)

# Compose the image rootfs for a bwrap smoke:
R=/var/tmp/ocA; mkdir -p "$R"
tar xzf bazel-bin/core/opencode_rootfs.tar.gz -C "$R"
for t in plugin onnxruntime model config; do tar xf bazel-bin/core/magic_context_${t}_tar.tar -C "$R"; done

bwrap --bind "$R" / --dev /dev --proc /proc --tmpfs /tmp \
  --ro-bind /etc/resolv.conf /etc/resolv.conf \
  --setenv HOME /root --setenv ORT_DISABLE_TELEMETRY 1 --setenv BUN_BE_BUN 1 \
  --chdir /root/.config/opencode/plugins/opencode-magic-context \
  /bin/opencode -e '…'   # see REPORT.md §3 for the ORT session/inference snippet
```

## Gotchas
- **Do not switch to musl Bun/ORT**: the ORT addon is glibc-only; `ERR_DLOPEN_FAILED` on musl.
- **q8 is mandatory** in config while only `model_quantized.onnx` is bundled; fp32 would
  look for `onnx/model.onnx` and (with remote models on) download it.
- `BUN_BE_BUN=1 /bin/opencode -e …` is the escape hatch to run JS in the embedded Bun.
- bwrap emits `cpuinfo`/`cpuid` warnings because `/sys` isn't mounted; a real container has `/sys`.
- The repo has **many unrelated uncommitted changes**; do not revert them. Option A is a
  subset of `git status`.
- `/tmp` artifacts from earlier research (`/tmp/mcx/...`) are ephemeral; the committed
  `artifact.tar.gz` and the third_party pins are the durable sources.

## Key docs
- `.parallel-implement/option-a-native-implementation/REPORT.md` (this implementation)
- `.parallel-implement/option-a-native-implementation/DEFECTS.md` (15 defects; 2 High, 4 Medium, 9 Low)
- `.parallel-implement/onnxruntime-node-bun-research/REPORT.md` (Bun/Node/musl evidence)
- `.parallel-implement/magic-context-model-pinning/` (q8 model + `/data` design)
- `.parallel-implement/opencode-magic-context-research/CONCEPT_MAP.md` (plugin design)
