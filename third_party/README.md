# third_party

Vendored source code and third-party integration points live here.

Prefer normal Bazel module dependencies in `MODULE.bazel`. When source must be
vendored, add a `BUILD.bazel` beside it and define explicitly loaded targets.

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
