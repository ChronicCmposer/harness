# Work report — concept map + `/data` storage routing (magic-context)

Date: 2026-12-08
Scope: add the ASCII concept map for the model pinning/bundling design, and
route the plugin's storage directory to `/data` via an image environment
variable set in `//core`. Only `core/BUILD.bazel` was changed (one `oci_image`
stanza); no other build file was touched.
Companion: `CONCEPT_MAP.md` (the diagram), `DEFECTS.md` (defect log), and the
`MODEL_MANIFEST.md` (authoritative per-file sizes/SHA-256; q8 selected).

## 1. The `//core` change (exact diff)

`core/BUILD.bazel`, on the `opencode_image` target:

```diff
 oci_image(
     name = "opencode_image",
     architecture = "arm64",
+    # The magic-context plugin (an OpenCode extension) stores its SQLite
+    # state, locks, and model cache under MAGIC_CONTEXT_STORAGE_DIR, which
+    # the plugin uses verbatim (no suffix is appended). Route it to /data,
+    # the writable volume deploy sites mount.
+    env = {"MAGIC_CONTEXT_STORAGE_DIR": "/data"},
     entrypoint = ["/bin/entrypoint"],
     os = "linux",
     tars = [":opencode_rootfs"],
 )
```

That is the entire change. It is style-consistent with the surrounding
alphabetical attribute order (`architecture`, `env`, `entrypoint`, `os`,
`tars`).

### Which image, and why

The env var is set **only on `opencode_image`** (loaded as
`harness/opencode:latest`). The magic-context plugin is an OpenCode extension,
so it executes inside the OpenCode application image; setting the variable on
the DeepSeek-harness image would have no effect on plugin behaviour. The
`harness_image` (`harness/deepseek-harness`) was deliberately left unchanged to
keep the edit minimal.

> Marked `[inferred]`: the repo does not vendor the plugin or ship a plugin
> manifest, so "magic-context runs under OpenCode" comes from the task brief and
> plugin identity (`opencode-magic-context`), not from an in-repo reference.

## 2. Proof that `oci_image(env=...)` is supported

`rules_oci` is pinned at `2.3.5` (`MODULE.bazel`). The external repo's
`oci/defs.bzl` shows the macro accepting `env` and rendering a dict to
`KEY=VALUE` lines:

- `oci/defs.bzl:124` — `env = None` in the `oci_image` signature.
- `oci/defs.bzl:151` — doc: "env: Environment variables provisioned by default
  to the running container."
- `oci/defs.bzl:187-195` — when `types.is_dict(env)` it generates a
  `write_file` named `<name>_write_env` with
  `content = ["{}={}".format(key, value) for ...]` and passes it down.

Runtime proof from this build:

```text
$ bazel query //core:opencode_image
//core:opencode_image

$ bazel build //core:opencode_image
INFO: Build completed successfully, 44 total actions
Target //core:opencode_image up-to-date:
  bazel-bin/core/opencode_image
```

The rendered env file and the final OCI config both contain the variable:

```text
$ cat bazel-bin/core/opencode_image.env.txt
MAGIC_CONTEXT_STORAGE_DIR=/data
$ jq '.config.Env' bazel-bin/core/opencode_image/blobs/sha256/ac414f...145
[
  "MAGIC_CONTEXT_STORAGE_DIR=/data"
]
```

So the image config's `Env` list is exactly `["MAGIC_CONTEXT_STORAGE_DIR=/data"]`.

## 3. `/data` routing semantics

`getMagicContextStorageResolution()` uses `MAGIC_CONTEXT_STORAGE_DIR`
**as-is** when set — no `cortexkit/magic-context` suffix is appended. The
resolution order is:

1. `MAGIC_CONTEXT_STORAGE_DIR` (absolute) → used verbatim;
2. else `$XDG_DATA_HOME/cortexkit/magic-context`;
3. else `~/.local/share/cortexkit/magic-context`.

Consequences of setting it to `/data`:

- The plugin writes its SQLite database, load locks (`.load.lock`), and
  `.pooling-metadata/` under `/data` directly (not `/data/cortexkit/...`).
- `/data` therefore **must be writable** at runtime and owned by the user the
  container runs as. The image env only routes the path; it does not create or
  chmod the directory. Deploy sites must mount a writable volume at `/data`
  (this report makes no claim that the entrypoint creates it — see D-DATA-2).
- Because `/data` can be a volume, anything baked into the image layer under
  `/data` (a `models/` symlink, pooling metadata) is masked by the mount. The
  model itself is intentionally placed under `<PLUGIN_ROOT>/models`, not
  `/data`, so the volume cannot hide the weights. Only the optional
  first-boot seeding under `/data/models` is at risk.

## 4. Model bundling flow (as drawn)

1. **Pin** — `Xenova/all-MiniLM-L6-v2` at commit
   `751bff37182d3f1213fa05d7196b954e230abad9`, Apache-2.0. **Q8-only bundle**:
   `config.json`, `tokenizer.json`, `tokenizer_config.json`, and
   `onnx/model_quantized.onnx` (22,972,370 B; total 23,685,047 B), each with a
   per-file SHA-256. The plugin config must set `embedding.local_dtype: q8`.
   Exact sizes/hashes: `MODEL_MANIFEST.md`.
2. **Fetch** — a separate `third_party/magic-context-model/` package; its
   `pin.json` holds a `files[]` manifest and the module extension performs one
   `ctx.download(output=<nested path>, sha256=...)` per file against
   `.../resolve/<commit>/<path>`.
3. **Expose** — generated public `filegroup`, alias `//third_party/...:model`
   tagged `manual` so `bazel build //...` does not download ~91 MB.
4. **Package** — `pkg_tar` with an explicit `files = {label: "models/..."}`
   mapping into `<PLUGIN_ROOT>`. Explicit mapping is required: a `srcs`
   filegroup from an external repo flattens paths and loses `onnx/`.
5. **Load** — transformers.js defaults `env.localModelPath` to
   `<package root>/models/`, so `<PLUGIN_ROOT>/models/Xenova/all-MiniLM-L6-v2/...`
   is found with no copy. `env.cacheDir = <storage>/models` is checked first.
6. **Optional zero-fetch seed** — pre-seed `/data/models` with a symlink to the
   plugin model dir and write
   `/data/models/.pooling-metadata/6f1b7d474d1fe77ecfbaccaf01cd42866377ac26806b644145f80275276e1bdb/resolution.json`
   (mean pooling + normalize) to skip the HF pooling preflight. Do this on first
   boot when `/data` is a volume.
7. **Image env** — `MAGIC_CONTEXT_STORAGE_DIR=/data` on `opencode_image` makes
   the runtime storage/cache root `/data`.

## 5. Self-review of the map

- **Width.** Verified max column width = **99** (`assert <= 100`). Ideal 80 was
  not met because the design has a parallel build lane and a config/storage
  lane; 99 keeps both readable without wrapping. `rstrip()` applied per line.
- **Borders.** Script scanned 7 boxes: every top/bottom row is unbroken
  `┌─┐`/`└─┘`, every content row starts and ends with `│`; zero side gaps.
- **Arrowheads.** No arrowhead is stamped on a `─` or `┌┐└┘` row. Vertical
  stems use their own `│` row then `▼`; both land on computed box-center
  columns (30 on the left lane, 83 on the right lane). The horizontal
  `◀┄┄store┄` edge fills its 9-column gap exactly and sits on content rows of
  both neighbouring boxes.
- **Glyphs.** One vocabulary: box-drawing only, all single-width; asserted no
  char outside ASCII + `─│┌┐└┘├┤┬┴┼▼▲▶◀┄┆`; no tabs.
- **Factual check against the brief/manifest.** Commit, license, file sizes,
  totals (q8 23,685,047 B), the `sha256("Xenova/all-MiniLM-L6-v2")`
  pooling dir prefix (`6f1b7d47...1bdb`), `localModelPath`/`cacheDir`
  semantics, verbatim `MAGIC_CONTEXT_STORAGE_DIR`, and the offline caveat
  (`no revision` → `main`, `allowRemoteModels=true`) all match. The map shows
  the model outside `/data`.
- **Self-review fixes applied.** (a) Initial arrow columns were off-by-one from
  geometric centers (used `LW//2` instead of `(LW-1)//2`); corrected to 30/83.
  (b) The `/data`→runtime edge originally pointed into `/data` (wrong
  direction) and was relabelled `store` pointing back to the runtime.
  (c) A stray trailing `}` in the `env` box was removed.

## 6. Remaining caveats

- **Volume masking (D-DATA-1/D5).** A `/data` mount masks image-layer content
  under `/data`. The model is safe (lives in `<PLUGIN_ROOT>`); only the optional
  `/data/models` symlink + pooling metadata must be recreated on first boot for
  a strict zero-fetch guarantee.
- **Writable `/data` (D-DATA-2).** Env routing does not create/chmod `/data`.
  The runtime user needs write access; otherwise loading and the `.load.lock`
  fail.
- **Runtime not pinned / remote enabled (D1/D3).** Plugin passes no `revision`
  (defaults to mutable `main`) and keeps `allowRemoteModels=true`. Bundling is
  necessary but not sufficient for hard offline; use egress policy or a small
  patch.
- **dtype (D6).** The bundle is q8-only, so `embedding.local_dtype: q8` is
  mandatory. The plugin default is fp32; without the config pin it looks for
  `onnx/model.onnx` and, with remote models enabled, downloads fp32.
- **License gap (D11).** Apache-2.0 is declared on the model card but no
  upstream `LICENSE` file exists; ship the license text + a `NOTICE` and seek
  legal review before redistribution.
- **Exact `<PLUGIN_ROOT>` `[unverified]`.** This repo does not vendor the
  OpenCode plugin tree, so the real staged path and whether OpenCode copies the
  plugin at startup must be confirmed in the deployed image.
