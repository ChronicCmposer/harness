# Third-party licenses shipped in the opencode image

These texts are installed at `/THIRD_PARTY_LICENSES/` in `//core:opencode_image`.

| Component | License | Text | Pinned by |
| --- | --- | --- | --- |
| Debian `libc6` (glibc) | LGPL-2.1-or-later | `LGPL-2.1-or-later.txt` | `third_party/glibc-userland/pin.json` |
| Debian `libstdc++6`, `libgcc-s1` | GPL-3.0-or-later WITH GCC-exception-3.1 | `GPL-3.0-or-later.txt`, `GCC-exception-3.1.txt` | `third_party/glibc-userland/pin.json` |
| `onnxruntime-node`, `onnxruntime-common` | MIT (Microsoft) | `MIT.txt` | `third_party/onnxruntime-node/pin.json` |
| `@cortexkit/opencode-magic-context` | MIT | `MIT.txt` | `third_party/opencode-magic-context/pin.json` |
| `Xenova/all-MiniLM-L6-v2` (q8 ONNX) | Apache-2.0 (declared on the model card) | `Apache-2.0.txt` | `third_party/magic-context-model/pin.json` |
| `direnv` | MIT | `MIT.txt` | `third_party/direnv/pin.json` |
| `gh` | MIT | `MIT.txt` | `third_party/gh/pin.json` |
| `yt-dlp` | Unlicense | `Unlicense.txt` | `third_party/yt-dlp/pin.json` |
| GNU `grep` | GPL-3.0-or-later | `GPL-3.0-or-later.txt` | `third_party/grep/pin.json` |
| `PCRE2` | BSD-3-Clause WITH PCRE2-exception | `PCRE2.txt` | `third_party/pcre2/pin.json` |

The per-package `NOTICE` files under `third_party/` remain the provenance
records; pinned versions and artifact hashes live in each package's `pin.json`.
The plugin bundle also carries its own `THIRD_PARTY_LICENSES/`.

The prebuilt `opencode` binary and its embedded Bun runtime are MIT-licensed;
see `third_party/opencode/LICENSE` and `third_party/opencode/NOTICE`. The
preserved source-build work under `third_party/opencode/source_build/` records
the Bun toolchain provenance in `third_party/bun/LICENSE` and
`third_party/bun/NOTICE`, with pinned versions in the corresponding `pin.json`
files. Bun statically links JavaScriptCore/WebKit and other libraries whose
license list is in `third_party/bun/LICENSE`; OpenCode's embedded dependency
notices are covered by its upstream repository and binary.

## Model license: legal review required

The upstream `Xenova/all-MiniLM-L6-v2` repository at the pinned commit has **no
`LICENSE` file**. Redistribution here relies on the Apache-2.0 declaration on
the model card and the `sentence-transformers/all-MiniLM-L6-v2` base model's
Apache-2.0 license. `Apache-2.0.txt` is included for convenience, but the model
component should be reviewed by legal before distribution.

## Source of license texts

The canonical texts were retrieved from the SPDX license-list-data repository
(`https://github.com/spdx/license-list-data`). They are verbatim license texts.
`PCRE2.txt` is the verbatim upstream `LICENCE.md` from the pinned PCRE2 source
release (version recorded in `third_party/pcre2/pin.json`).
