# third_party

Vendored source code and third-party integration points live here.

Prefer normal Bazel module dependencies in `MODULE.bazel`. When source must be
vendored, add a `BUILD.bazel` beside it and define explicitly loaded targets.

The `opencode` package pins the official prebuilt v2.6.7 linux-arm64 release
archive and binary. The `gh` package pins the GitHub CLI v2.108.0 linux-arm64
release archive and stripped binary. The `browse` package pins the `@opencode/browse-linux-arm64`
v0.5.1 npm tarball and native linux-arm64 relay/MCP binary. The `bubblewrap`
package pins the test-only Debian bookworm arm64 bubblewrap packages and
shared-library closure used by `//tools/bwrap`. The earlier source build is preserved under
`third_party/opencode/source_build/` with `manual` targets; `bun` pins the Bun
execution toolchain used by that preserved source build. See each package's
`README.md` and `NOTICE` for provenance, verification, and update steps.

## Verification

`//third_party:third_party_verification` runs the verifier against each
third-party subpackage's `pin.json`, `BUILD.bazel`, and
`*-module-extension.bzl` contract.

The Rust crates (`adler2`, `aho_corasick`, `cfg_if`, `crc32fast`, `filetime`,
`flate2`, `itoa`, `libc`, `log`, `memchr`, `miniz_oxide`, `regex`,
`regex_automata`, `regex_syntax`, `serde`, `serde_core`, `serde_json`, `tar`,
`zmij`) follow the same per-package contract: `third_party/<crate>/pin.json`
pins the crates.io `.crate` archive as a `source_only` download, the matching
`<crate>-module-extension.bzl` fetches it and generates the crate's BUILD from
that pin, and `BUILD.bazel` exports both plus a public `@<crate>//:<crate>`
alias. The serde crates also keep their source `patches/` and `overlays/`
beside the pin and apply them when the extension renders the BUILD.
