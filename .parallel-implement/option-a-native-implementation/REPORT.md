# Option A (glibc in-process) — implementation report

Date: 2026-12-08
Scope: keep the glibc OpenCode asset, give the image a glibc userland, vendor the
onnxruntime-node linux/arm64 slice, bundle the q8 model, configure the plugin for
native ONNX under Bun, and route storage to `/data`.

Status: **the image builds and the native path works end-to-end** (OpenCode starts,
onnxruntime-node loads, a real MiniLM q8 inference returns `[1,16,384]`, DNS works).
Two documented gaps remain: the plugin is pinned as a prebuilt self-contained
artifact instead of being rebuilt in-repo with Bun, and `/data` model-cache/pooling
seeding is not implemented.

---

## 1. What the interrupted run had already implemented

The previous (interrupted) task had already added the scaffolding below; I verified
it and completed the missing runtime pieces.

New third_party packages (all pass the repo verifier):

| Package | Pin | Role |
| --- | --- | --- |
| `third_party/glibc-userland` | Debian bookworm arm64 `libc6 2.36-9+deb12u14`, `libstdc++6 12.2.0-14+deb12u1`, `libgcc-s1 12.2.0-14+deb12u1`, each sha256-pinned | glibc loader/libc/libm/libpthread/libdl/librt/libresolv + libstdc++/libgcc for the glibc OpenCode binary and ORT |
| `third_party/onnxruntime-node` | npm `onnxruntime-node@1.30.0` + `onnxruntime-common@1.30.0` | prunes the 288 MiB npm package to the linux/arm64 slice (`dist/`, `lib/`, `bin/napi-v6/linux/arm64/*`) |
| `third_party/magic-context-model` | HF `Xenova/all-MiniLM-L6-v2` @ `751bff37…abad9`, q8 | four files: `config.json`, `tokenizer.json`, `tokenizer_config.json`, `onnx/model_quantized.onnx` |
| `third_party/opencode-magic-context` | npm base `0.49.125` + committed self-contained `artifact.tar.gz` (sha `50dcc2f6…9553`) | prebuilt plugin bundle with P1/P2 patches applied at fetch time |

`MODULE.bazel` was wired with `use_extension`/`use_repo` for all four, and
`core/BUILD.bazel` gained the image tars, the plugin config, and the env:
`HOME=/root`, `MAGIC_CONTEXT_STORAGE_DIR=/data`, `ORT_DISABLE_TELEMETRY=1`.
The q8-only model and the `/data` routing from the prior design are honored.

## 2. What I completed / fixed this pass

The first native smoke test failed with:

```text
ERROR: librt.so.1: cannot open shared object file: No such file or directory
```

`libonnxruntime.so.1` NEEDs `librt.so.1` (and glibc's `getaddrinfo` needs
`libresolv`/NSS), but `core/BUILD.bazel` mapped only a subset of the glibc files.
I added:

- `lib/aarch64-linux-gnu/librt.so.1`
- `lib/aarch64-linux-gnu/libresolv.so.2`
- `lib/aarch64-linux-gnu/libnss_dns.so.2`
- `lib/aarch64-linux-gnu/libnss_files.so.2`
- `lib/aarch64-linux-gnu/libnss_compat.so.2`
- `etc/nsswitch.conf` (`write_file`: `hosts: files dns`, plus passwd/group files),
  with mode `0644`.

Without `/etc/nsswitch.conf` and the NSS modules, OpenCode's Bun networking would
have failed to resolve hostnames. With them, DNS resolves.

## 3. Verification (commands + results)

Build:

```text
$ bazel build //core:opencode_image
INFO: Build completed successfully
Target //core:opencode_image up-to-date: bazel-bin/core/opencode_image
```

Image exec (composed rootfs = `opencode_rootfs` + the four magic-context tars,
run under `bwrap`):

```text
$ bwrap --bind /var/tmp/ocA / … /bin/opencode --version
opencode v2.4.5
```

Native ONNX (inside the composed image, `BUN_BE_BUN=1`):

```text
ORT_OK last_hidden_state [1,16,384] float32
```

Plugin import:

```text
plugin import ok; default type object keys ["id","server","setup"]
```

DNS (with `/etc/resolv.conf` bind-mounted):

```text
DNS 3.171.171.128
```

Repo verification:

```text
$ ./tools/verify.sh
bazel build //...            PASS
bazel test //third_party/... 25/26 pass
  PASS //third_party:verify_glibc_userland
  PASS //third_party:verify_onnxruntime_node
  PASS //third_party:verify_magic_context_model
  PASS //third_party:verify_opencode_magic_context
  FAIL //third_party:verify_cpython
```

`verify_cpython` fails with `cannot statically evaluate the _render_build_file
template`. This is a pre-existing local change to
`third_party/cpython/cpython-module-extension.bzl` (48 insertions/9 deletions in
the working tree) that changed the renderer from one parameter to
`_render_build_file(binary, lib_dir)`, while the verifier only statically evaluates
single-parameter `%` renderers. It is unrelated to Option A.

## 4. Verified artifact contents

- `/bin/opencode` — 265,931,768 B, glibc `PT_INTERP=/lib/ld-linux-aarch64.so.1`.
- glibc userland under `/lib/aarch64-linux-gnu` and `/usr/lib/aarch64-linux-gnu`;
  `/lib/ld-linux-aarch64.so.1` symlink.
- Plugin at `/root/.config/opencode/plugins/opencode-magic-context` with `dist/`,
  `package.json`, `models/Xenova/all-MiniLM-L6-v2/onnx/model_quantized.onnx`,
  and `node_modules/{onnxruntime-node,onnxruntime-common,onnxruntime-web,ai-tokenizer,…}`.
- Config `/root/.config/cortexkit/magic-context.jsonc`:
  `provider=local`, `local_runtime=native`, `local_dtype=q8`, `auto_update=false`.
- Image env: `HOME=/root`, `MAGIC_CONTEXT_STORAGE_DIR=/data`, `ORT_DISABLE_TELEMETRY=1`.

## 5. Remaining gaps

1. **Plugin is not rebuilt in-repo.** `third_party/opencode-magic-context` pins a
   committed 9.44 MB `artifact.tar.gz` (derived bundle, sha `50dcc2f6…9553`) and
   applies P1 (`onnxruntime-node` try/catch) and P2 (`sharp` optional import) at
   fetch time. There is no `third_party/bun` toolchain + `bun_build` rule. This is
   reproducible at the artifact hash but not rebuildable from the npm tarball.
2. **No `/data` model-cache/pooling seed.** The model is bundled at
   `<PLUGIN_ROOT>/models` and found via `localModelPath`; the plugin's first-use
   pooling-metadata preflight still contacts HF (`resolve/main`). DNS now works, so
   this is an offline/strict-zero-fetch gap, not a functional failure.
3. **`verify_cpython` red** (pre-existing, see §3).
4. **Host-tool use in repository rules.** The extensions shell out to `tar`,
   `dpkg-deb`/`ar` (glibc-userland) and `tar` (onnxruntime-node) via `ctx.execute`,
   so fetching depends on those host tools. Downloads remain sha256-verified.
5. **No Bazel image smoke test.** The `/bin/opencode --version`, native ORT, and
   DNS checks above were run manually under `bwrap`; they are not a `sh_test`.
6. **Runtime user/permissions.** The image runs as root (`HOME=/root`); glibc files
   are `0555` in the tar and the plugin tree is root-owned. `/data` must be a
   writable volume. A non-root runtime user would need ownership/mode changes.
7. **`intraOpNumThreads` is not explicitly capped.** The plugin may use ORT defaults;
   on a CPU-quota-limited container this can oversubscribe. Set it if the plugin
   exposes the option (or via session options) and benchmark.

## 6. Self-review

- Build: `bazel build //core:opencode_image` is green; the four new
  `verify_*` targets pass.
- Runtime: actually executed `/bin/opencode --version`, ORT session creation, a real
  `[1,16,384]` inference, and DNS lookup inside the composed image — not just static
  inspection.
- The `librt`/NSS additions were discovered by the failed smoke test, then re-tested
  green.
- Not exercised: a full OpenCode session with the plugin loaded (needs a provider
  config/credentials), the plugin's own native embedding wrapper, `/data` as a real
  mounted volume, and a non-root runtime user.
- The bwrap runs show `cpuinfo`/`cpuid` warnings because `/sys` is not mounted;
  a real container has `/sys` and should not emit them.

## 7. Files changed this pass

- `core/BUILD.bazel` — added `librt.so.1`, `libresolv.so.2`, `libnss_{dns,files,compat}.so.2`,
  `etc/nsswitch.conf` (target + mode), and the corresponding rootfs mappings.
- (From the interrupted run, verified here) `MODULE.bazel`, `third_party/glibc-userland/`,
  `third_party/onnxruntime-node/`, `third_party/magic-context-model/`,
  `third_party/opencode-magic-context/`, `core/BUILD.bazel` image tars/config/env.
