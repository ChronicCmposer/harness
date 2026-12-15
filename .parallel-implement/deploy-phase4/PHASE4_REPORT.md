# Phase 4 Report — Remove Baked Plugin/Config Image Layers and Mounted-Plugin Tests

## Files changed / created / removed

Removed (legacy flat plugin/image targets):
- `plugins/opencode/current-time/BUILD.bazel`: removed `current_time_plugin_tar`; kept `current_time_plugin_archive`.
- `plugins/opencode/direnv/BUILD.bazel`: removed `direnv_plugin_tar` and `direnv_config_tar`; kept `direnv_plugin_archive`.
- `plugins/opencode/no-bash-contract/BUILD.bazel`: removed `no_bash_contract_plugin_tar`; kept `no_bash_contract_plugin_archive`.
- `plugins/opencode/count-deepseek-tokens/BUILD.bazel`: removed `count_deepseek_tokens_plugin_tar`, `runtime_tools`, `runtime_tokenizer`, and `deepseek_tokenizer_runtime_tar`; kept `count_deepseek_tokens_plugin_archive`, `py_binary`, and `py_test`. Removed now-unused `pkg_files`/`pkg_attributes` load.
- `plugins/opencode/magic-context/BUILD.bazel`: removed `_PLUGIN_ROOT`, `_MODEL_ROOT`, `magic_context_plugin_files`, `magic_context_plugin_tar`, `magic_context_onnxruntime_files`, `magic_context_onnxruntime_tar`, and `magic_context_model_tar`; kept `magic_context_plugin_archive`, archive helper `pkg_files`, `_ARCHIVE_MODEL_ROOT`, and `exports_files(["magic-context.jsonc"])`. Widened the `magic-context.jsonc` export visibility to include `//core:__pkg__` for the mount test's runfile.

Created:
- `core/opencode_image_test_helpers.go` — shared helpers moved out of `opencode_image_test.go` (`extractLayer`, `tarFileMode`, `resolveTestPath`, `readJSONFile`, `ociBlobPath`, `assertImageEnv`, `bwrapBaseArgs`, `runBwrap`, `runBwrapWithInput`, `findTransformersBundle`, shared `bundledModel`/`modelLinkRel` constants).
- `core/opencode_mount_test.go` — new `//core:opencode_mount_test` deployment/mounted-plugin integration test.
- `.parallel-implement/deploy-phase4/PHASE4_REPORT.md`, `.parallel-implement/deploy-phase4/DEFECTS.md`.

Modified:
- `core/BUILD.bazel`:
  - `opencode_image.tars` reduced to `:opencode_rootfs`,
    `//third_party/cpython:cpython_runtime_tar`,
    `//third_party/licenses:licenses_tar`.
  - `opencode_image_test` args/data reduced to the three image layers plus the
    OCI image directory; uses the new shared helper source.
  - Added `opencode_mount_test` (`local`, `no-sandbox`, linux/aarch64, pure Go)
    with data deps on image layers, `//deploy:deploy`, `//plugins:plugins_index`,
    the five per-plugin archives, `//core:direnv.toml`, and
    `//plugins/opencode/magic-context:magic-context.jsonc`.
- `core/opencode_entrypoint.c`: `MC_BUNDLED_MODEL` updated from
  `/config/opencode/plugins/opencode-magic-context/models/Xenova/all-MiniLM-L6-v2`
  to `/config/opencode/plugins/magic-context/models/Xenova/all-MiniLM-L6-v2`.
  NativeLink rc write, `/data` seeding, CPU cap export, and exec behavior are
  unchanged.
- `core/opencode_image_test.go`: rewritten as an image-only contract test.
- `deploy/README.md`, `README.md`, `AGENTS.md`: documentation updated to the
  mounted-plugin/config contract and the new mount test target.

No legacy removed target names remain referenced outside historical
`.parallel-implement` reports (`grep` confirmed only `_ARCHIVE_MODEL_ROOT` in
the archive target and comment text in the new test).

## Image layer / tar changes

`//core:opencode_image` now has exactly three layers, in order:

1. `:opencode_rootfs`
2. `//third_party/cpython:cpython_runtime_tar`
3. `//third_party/licenses:licenses_tar`

The image no longer contains any plugin or deployment-config payload. Layer
inspection of the built OCI image showed `layer_count=3`, with zero entries
matching `config/opencode/plugins`, `config/direnv`, `config/cortexkit`, or
`opt/deepseek-tokenizer` across all three layer blobs:

```
layer_count= 3
layer 0: size=161075414 entries=481 forbidden=[] (count=0)
layer 1: size=200796160 entries=3497 forbidden=[] (count=0)
layer 2: size=92160 entries=7 forbidden=[] (count=0)
```

`//:harness_opencode_arm64_deployment` is unchanged in contract and still
contains `deploy` (0755), `plugins/index.json`, all five
`plugins/<name>.tar.gz` archives, `config/direnv/direnv.toml`,
`config/cortexkit/magic-context.jsonc`, `tarball.tar`, and `BUILD-INFO.txt`
(verified with `tar -tzf`).

## Test migration strategy

`//core:opencode_image_test` now verifies image-only behavior:
- extracts exactly the three image layers in order and preserves file modes;
- checks `/data`, `/state`, `/cache`, `/config` modes and OCI XDG env;
- asserts absence of baked plugin/config payloads:
  `/config/opencode/plugins/opencode-magic-context`,
  `/config/opencode/plugins/{current-time,direnv,no-bash-contract,count_deepseek_tokens}.ts`,
  `/config/direnv/direnv.toml`, `/config/cortexkit/magic-context.jsonc`,
  `/opt/deepseek-tokenizer`;
- keeps `/opt/cpython/bin/python3.15` presence and `--version` check,
  `/bin/direnv` mode/version, `/bin/opencode --version`, entrypoint cgroup CPU
  cap export, `/data` model-symlink seeding to the new `magic-context` path,
  pooling resolution seeding, and dangling-symlink repair;
- removes ORT probing, P3 bundle inspection, bundled-model directory existence,
  and DeepSeek tokenizer smoke, moving them to the mount test.

`//core:opencode_mount_test` covers the mounted-plugin deployment simulation:
- copies the Bazel-provided plugin index, per-plugin archives, and config files
  into a temporary deployment root using the real deployment layout;
- runs the real `//deploy:deploy` executable with temporary `containerd`/`ctr`
  version shims and a test `BRAVE_API_KEY` to stage plugins/config into
  temporary host directories;
- verifies staged directories use the settled names (`current-time`, `direnv`,
  `no-bash-contract`, `count-deepseek-tokens`, `magic-context`) and that no
  legacy `opencode-magic-context` directory is created;
- mounts the staged host plugin directory at `/config/opencode/plugins` and
  host config directory at `/config` with `bwrap --bind`;
- verifies runtime visibility of plugin files, config files, and absence of
  legacy flat plugin paths;
- verifies mounted config contents (`/config/direnv/direnv.toml` with
  `/root/dev/` allowlist and `/config/cortexkit/magic-context.jsonc`);
- verifies the P3 `MAGIC_CONTEXT_INTRA_OP_THREADS` marker in the staged
  transformers bundle and creates an actual onnxruntime-node session from the
  mounted `magic-context` plugin;
- runs the entrypoint with mounts and verifies the seeded
  `/data/models/Xenova/all-MiniLM-L6-v2` symlink targets
  `/config/opencode/plugins/magic-context/models/...`, resolves to a directory
  inside the container, and that the pooling resolution exists;
- runs
  `/opt/cpython/bin/python3.15 /config/opencode/plugins/count-deepseek-tokens/count_tokens.py`
  with stdin and asserts a positive `token_count`.

## Verification commands / results

1. Build — exit 0:
   ```
   bazel build --workspace_status_command=/bin/true \
     //deploy/... //plugins/... //core/... //:harness_opencode_arm64_deployment
   ```
   Result: `Analyzed 35 targets ... Build completed successfully`.

2. Deploy/plugin-index tests — exit 0:
   ```
   bazel test --workspace_status_command=/bin/true \
     //deploy/... //tools/plugin_index/... --test_output=errors
   ```
   Result: `//deploy:deploy_test PASSED`, `//tools/plugin_index:plugin_index_test PASSED`.

3. Image test — exit 0:
   ```
   bazel test --workspace_status_command=/bin/true \
     //core:opencode_image_test --nocache_test_results --test_output=errors
   ```
   Result: `//core:opencode_image_test PASSED in 2.8s`.

4. Mount test — exit 0:
   ```
   bazel test --workspace_status_command=/bin/true \
     //core:opencode_mount_test --nocache_test_results --test_output=errors
   ```
   Result: `//core:opencode_mount_test PASSED in 6.7s`.

5. Extra targeted tests — exit 0:
   ```
   bazel test --workspace_status_command=/bin/true \
     //plugins/opencode/count-deepseek-tokens:tokenizer_test \
     //core:rootfs_git_test //core:rootfs_applets_test --test_output=errors
   ```
   Result: all three `PASSED`.

6. Deployment tar inspection:
   ```
   tar -tzf bazel-out/aarch64-fastbuild/bin/harness_opencode_arm64_deployment.tar.gz | sort
   ```
   Contains: `BUILD-INFO.txt`, `config/cortexkit/magic-context.jsonc`,
   `config/direnv/direnv.toml`, `deploy`, all five
   `plugins/<name>.tar.gz`, `plugins/index.json`, and `tarball.tar`.

7. Image layer inspection (Python OCI blob scan) — see layer results above;
   zero baked plugin/config entries.

## Remaining items

- None required for this phase. Deployment/runtime mounting remains a host-side
  responsibility as documented; the mount test simulates it with `bwrap --bind`.
