# third_party

Vendored source code and third-party integration points live here.

Prefer normal Bazel module dependencies in `MODULE.bazel`. When source must be
vendored, add a `BUILD.bazel` beside it and define explicitly loaded targets.

The `opencode` package pins the official prebuilt v2.6.6 linux-arm64 release
archive and binary. The `browse` package pins the `@opencode/browse-linux-arm64`
v0.5.1 npm tarball and native linux-arm64 relay/MCP binary. The earlier source build is preserved under
`third_party/opencode/source_build/` with `manual` targets; `bun` pins the Bun
execution toolchain used by that preserved source build. See each package's
`README.md` and `NOTICE` for provenance, verification, and update steps.

## Verification

`//third_party:third_party_verification` runs the verifier against each
third-party subpackage's `pin.json`, `BUILD.bazel`, and
`*-module-extension.bzl` contract.

The Rust crates (`adler2`, `cfg_if`, `crc32fast`, `filetime`, `flate2`, `libc`,
`log`, `miniz_oxide`, `tar`, plus the `rust` manifest package) use a different
pinning model: `third_party/rust/pins.json` is the single source of truth and
`third_party/rust/rust_crate.bzl` validates and renders each crate's BUILD
overlay when the repository rule runs. They are listed as explicit overrides in
`third_party/BUILD.bazel` so the module-extension verifier does not require
per-crate `pin.json`/extension files; they remain pinned and sha256-checked by
the crate repo rule.
