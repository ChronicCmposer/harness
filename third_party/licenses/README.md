# Third-party licenses shipped in the opencode image

These texts are installed at `/THIRD_PARTY_LICENSES/` in `//core:opencode_image`.

| Component | Version / commit | License | Text |
| --- | --- | --- | --- |
| Debian `libc6` (glibc) | `2.36-9+deb12u14` | LGPL-2.1-or-later | `LGPL-2.1-or-later.txt` |
| Debian `libstdc++6`, `libgcc-s1` | `12.2.0-14+deb12u1` | GPL-3.0-or-later WITH GCC-exception-3.1 | `GPL-3.0-or-later.txt`, `GCC-exception-3.1.txt` |
| `onnxruntime-node`, `onnxruntime-common` | `1.30.0` | MIT (Microsoft) | `MIT.txt` |
| `@cortexkit/opencode-magic-context` | `0.49.125` | MIT | `MIT.txt` |
| `Xenova/all-MiniLM-L6-v2` (q8 ONNX) | `751bff37...abad9` | Apache-2.0 (declared on the model card) | `Apache-2.0.txt` |
| `direnv` | `2.37.1` | MIT | `MIT.txt` |
| `gh` | `2.108.0` | MIT | `MIT.txt` |
| `yt-dlp` | `2026.12.12` | Unlicense | `Unlicense.txt` |
| GNU `grep` | `3.12` | GPL-3.0-or-later | `GPL-3.0-or-later.txt` |
| `PCRE2` | `10.50` | BSD-3-Clause WITH PCRE2-exception | `PCRE2.txt` |

The per-package `NOTICE` files under `third_party/` remain the provenance
records. The plugin bundle also carries its own `THIRD_PARTY_LICENSES/`.

The prebuilt `opencode` v2.6.7 binary and its embedded Bun runtime are
MIT-licensed; see `third_party/opencode/LICENSE` and
`third_party/opencode/NOTICE`. The preserved source-build work under
`third_party/opencode/source_build/` records the Bun 1.4.4 toolchain provenance
in `third_party/bun/LICENSE` and `third_party/bun/NOTICE`. Bun statically links
JavaScriptCore/WebKit and other libraries whose license list is in
`third_party/bun/LICENSE`; OpenCode's embedded dependency notices are covered
by its upstream repository and binary.

## Model license: legal review required

The upstream `Xenova/all-MiniLM-L6-v2` repository at the pinned commit has **no
`LICENSE` file**. Redistribution here relies on the Apache-2.0 declaration on
the model card and the `sentence-transformers/all-MiniLM-L6-v2` base model's
Apache-2.0 license. `Apache-2.0.txt` is included for convenience, but the model
component should be reviewed by legal before distribution.

## Source of license texts

The canonical texts were retrieved from the SPDX license-list-data repository
(`https://github.com/spdx/license-list-data`). They are verbatim license texts.
`PCRE2.txt` is the verbatim upstream `LICENCE.md` from the pinned PCRE2 10.50
source release.
