# Model manifest — `Xenova/all-MiniLM-L6-v2`

Status: verified against the Hugging Face API and by downloading every listed file on 2026-12-08.
Scope: the ONNX embedding model used by `@cortexkit/opencode-magic-context@0.49.125` as its default local model.

## 1. Repository identity

| Field | Value |
| --- | --- |
| Model repo | `Xenova/all-MiniLM-L6-v2` |
| HF model id in plugin config | `Xenova/all-MiniLM-L6-v2` (`src/config/schema/magic-context.ts:28`) |
| Pipeline | `feature-extraction` |
| Bundled dtype | **q8** (`onnx/model_quantized.onnx`); fp32 not bundled |
| Architecture | BERT, 6 layers, hidden size 384, 22M params, 384-dim output |
| Pinned commit (`sha`) | `751bff37182d3f1213fa05d7196b954e230abad9` |
| Commit date | 2025-07-22T16:42:24Z (`lastModified` from HF API) |
| License (model card) | Apache-2.0 (`cardData.license = "apache-2.0"`) |
| Base model | `sentence-transformers/all-MiniLM-L6-v2` (`config.json` `_name_or_path`) |
| API metadata | <https://huggingface.co/api/models/Xenova/all-MiniLM-L6-v2> |
| Tree metadata | <https://huggingface.co/api/models/Xenova/all-MiniLM-L6-v2/tree/main?recursive=true&expand=true> |

The commit is immutable from the client's point of view: `resolve/<commit>/...` responses carry
`x-repo-commit: 751bff37182d3f1213fa05d7196b954e230abad9`. Do not pin a redirect target
(`us.aws.cdn.hf.co/...`); the signed URL expires and the host is not a stable origin.

## 2. Minimal file set (verified)

The plugin calls `pipeline("feature-extraction", "Xenova/all-MiniLM-L6-v2", { dtype })` without
passing `revision`, without `local_files_only`, and without a custom `model_file_name`
(`dist/index-5j3spfvd.js:1635-1637`). transformers.js therefore loads:

- `config.json` — required by `AutoConfig` and `get_model_files` (`dist/transformers.node-3zqr6k1w.js:21474-21484`).
- `tokenizer.json` and `tokenizer_config.json` — `get_tokenizer_files` only returns the
  tokenizer pair when `tokenizer_config.json` exists (`...:14344-14347`); with only
  `tokenizer.json` present, the first embedding attempt still tries to fetch
  `tokenizer_config.json` (verified: `FAIL NETWORK BLOCKED .../tokenizer_config.json`).
- `onnx/model_quantized.onnx` for `dtype=q8` (suffix `"_quantized"`), which is
  the **selected/bundled** variant; see `...:13439-13451` and `...:20501-20510`.
  (`onnx/model.onnx` would be used only for `dtype=fp32`, which is not bundled.)

Not required for this task:

- `vocab.txt` — the fast tokenizer uses `tokenizer.json`; not read.
- `special_tokens_map.json` — not read; the special tokens are in `tokenizer_config.json`.
- `preprocessor_config.json` — `feature-extraction` is task type `"text"`, so
  `include_processor` is false (`...:28457-28464`, `...:28506-28511`). The repo does not contain one.
- `README.md`, `.gitattributes` — documentation only.

This was verified with the real `@huggingface/transformers@4.3.0` (the version fingerprinted by the
plugin as `transformers@4.3.0`), a cache containing only the four files above, `env.fetch` replaced
with a throwing function, and `allowRemoteModels=true`:

```text
fp32 cache:  OK [1, 384] fetched []
q8 cache:    OK [1, 384] fetched []
symlinked cache dir: OK [1, 384] fetched []
localModelPath with empty cache: OK [1, 384] fetched []
```

## 3. Per-file manifest

`sha256` is the content hash. For LFS files, it is the `lfs.oid` reported by the HF tree API and
was re-computed after download. For plain Git files, the API only reports `oid` (a Git blob SHA-1,
not a content SHA-256), so the SHA-256 was computed after download.

URL prefix: `https://huggingface.co/Xenova/all-MiniLM-L6-v2/resolve/751bff37182d3f1213fa05d7196b954e230abad9/`

### 3.1 Not bundled — fp32 (alternative reference)

| Path | Bytes | LFS? | HF `oid` (Git blob SHA-1) | SHA-256 (content) |
| --- | ---: | :---: | --- | --- |
| `config.json` | 650 | no | `72147e4ff4426ebedbfa2146c4a0999def51a313` | `7135149f7cffa1a573466c6e4d8423ed73b62fd2332c575bf738a0d033f70df7` |
| `tokenizer.json` | 711,661 | no | `c17ed520ed8438736732a54957a69306b8822215` | `da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0` |
| `tokenizer_config.json` | 366 | no | `37fca74771bc76a8e01178ce3a6055a0995f8093` | `9261e7d79b44c8195c1cada2b453e55b00aeb81e907a6664974b4d7776172ab3` |
| `onnx/model.onnx` | 90,387,606 | **yes** | `e0fdb34b85735f843316aa3604c431583a53b13b` | `759c3cd2b7fe7e93933ad23c4c9181b7396442a2ed746ec7c1d46192c469c46e` |

**fp32 total: 91,100,283 bytes (86.88 MiB) — not shipped.** `gzip -9` of `onnx/model.onnx` alone: 82,772,654 bytes.

### 3.2 Required, q8 (selected; config must set `embedding.local_dtype: q8`)

| Path | Bytes | LFS? | HF `oid` (Git blob SHA-1) | SHA-256 (content) |
| --- | ---: | :---: | --- | --- |
| `config.json` | 650 | no | `72147e4ff4426ebedbfa2146c4a0999def51a313` | `7135149f7cffa1a573466c6e4d8423ed73b62fd2332c575bf738a0d033f70df7` |
| `tokenizer.json` | 711,661 | no | `c17ed520ed8438736732a54957a69306b8822215` | `da0e79933b9ed51798a3ae27893d3c5fa4a201126cef75586296df9b4d2c62a0` |
| `tokenizer_config.json` | 366 | no | `37fca74771bc76a8e01178ce3a6055a0995f8093` | `9261e7d79b44c8195c1cada2b453e55b00aeb81e907a6664974b4d7776172ab3` |
| `onnx/model_quantized.onnx` | 22,972,370 | **yes** | `bdb02d11c4446148e92a9210ab4d1013b3450a72` | `afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1` |

**q8 total: 23,685,047 bytes (22.59 MiB).** `gzip -9` of `onnx/model_quantized.onnx`: 16,204,070 bytes.

Note: `onnx/model_int8.onnx` is byte-identical to `onnx/model_quantized.onnx` at this commit
(same size and same LFS SHA-256 `afdb6f…`). The plugin's `q8` dtype selects the `_quantized`
filename; `int8` would select `_int8`. Bundling one quantized file is enough for `q8`.

### 3.3 Optional files (not needed)

| Path | Bytes | LFS? | SHA-256 (content) |
| --- | ---: | :---: | --- |
| `special_tokens_map.json` | 125 | no | `b6d346be366a7d1d48332dbc9fdf3bf8960b5d879522b7799ddba59e76237ee3` |
| `vocab.txt` | 231,508 | no | `07eced375cec144d27c900241f3e339478dec958f92fddbc551f295c992038a3` |
| `README.md` | 1,767 | no | `63ea99bf681a2e9eda4f6a537d5ed8fda95d1677111656da37e9cfd080c3af02` |
| `.gitattributes` | 1,477 | no | not needed |

fp32 minimal set plus the optional files above: 91,335,160 bytes. (The full repo also contains the
other ONNX dtype variants and is much larger; they are not needed.)

## 4. License and attribution

- The model card declares `license: apache-2.0`.
- Neither `Xenova/all-MiniLM-L6-v2` nor its base repo `sentence-transformers/all-MiniLM-L6-v2`
  contains a `LICENSE` file at the pinned commit (HF API sibling lists and `resolve/main/LICENSE`
  → 404). The declared license is still Apache-2.0.
- When redistributing the weights, include:
  - the Apache-2.0 license text;
  - a `NOTICE` naming `Xenova/all-MiniLM-L6-v2`, commit
    `751bff37182d3f1213fa05d7196b954e230abad9`, the source URL, the base model
    `sentence-transformers/all-MiniLM-L6-v2`, and the fact that the ONNX conversion was produced
    by Xenova;
  - the per-file SHA-256 list above.
- This is a provenance note, not legal advice; a legal review of the missing upstream LICENSE file
  is advisable before redistribution.

## 5. Verification commands used

```sh
# Repo identity and license
curl -s https://huggingface.co/api/models/Xenova/all-MiniLM-L6-v2

# Per-file sizes and LFS SHA-256
curl -s 'https://huggingface.co/api/models/Xenova/all-MiniLM-L6-v2/tree/main?recursive=true&expand=true'

# Download at the pinned commit and hash
base=https://huggingface.co/Xenova/all-MiniLM-L6-v2/resolve/751bff37182d3f1213fa05d7196b954e230abad9
curl -sL "$base/onnx/model_quantized.onnx" -o model_quantized.onnx
sha256sum model_quantized.onnx
# afdb6f1a0e45b715d0bb9b11772f032c399babd23bfc31fed1c170afc848bdb1

# Ignore the expiring redirect, keep the commit
curl -sIL "$base/onnx/model_quantized.onnx" | grep -i 'x-repo-commit\|x-linked-etag\|location'
```

A Bazel repository-rule prototype using these URLs, `ctx.download(output=<nested path>, sha256=...)`,
and an `onnx/model_quantized.onnx` download was run in `/var/tmp/mc_bazel` (Bazel 9.3.3). It
completed successfully and the downloaded q8 file hashed to `afdb6f…`, confirming that Bazel
follows the HF redirects, creates nested output directories, and verifies the SHA-256.

## 6. Runtime revision caveat

The build-time pin uses the immutable commit above. The plugin does **not** pass a `revision` to
transformers.js, so any runtime fallback download uses transformers.js' default revision `main`
(`dist/transformers.node-3zqr6k1w.js:864`, `:6969`, `:28539`: `remotePathTemplate = "{model}/resolve/{revision}/"`, `revision = "main"`).
The pooling-metadata preflight also hardcodes `resolve/main/...` (`dist/index-5j3spfvd.js:330-338`).
Build-time pinning alone therefore does not make a runtime fallback fetch the pinned commit. The
bundle must be complete, and hard offline requires disabling remote models or patching the plugin.
