# magic-context-model

Bundled local embedding model for `@cortexkit/opencode-magic-context`.

| Field | Value |
| --- | --- |
| Model | `Xenova/all-MiniLM-L6-v2` |
| Pinned commit | `751bff37182d3f1213fa05d7196b954e230abad9` |
| Pipeline | `feature-extraction`, 384-dimensional output |
| Bundled dtype | **q8 only** (`onnx/model_quantized.onnx`) |
| License | Apache-2.0 (declared by the model card) |

Files (each downloaded and SHA-256-verified independently):

| Path | Bytes |
| --- | ---: |
| `config.json` | 650 |
| `tokenizer.json` | 711,661 |
| `tokenizer_config.json` | 366 |
| `onnx/model_quantized.onnx` | 22,972,370 |

The plugin default dtype is `fp32`, so the image config must set
`embedding.local_dtype: "q8"`; otherwise transformers.js looks for the unbundled
`onnx/model.onnx`. The four-file set is exactly what the pipeline reads for q8.

`//core` packages these into
`<PLUGIN_ROOT>/models/Xenova/all-MiniLM-L6-v2/...` with an explicit
`pkg_tar(files = {label: dest})` mapping, so the `onnx/` subdirectory is
preserved.
