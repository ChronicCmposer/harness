# nativelink

This package pins and downloads the prebuilt `NativeLink v1.10.3` linux-arm64
binary from the upstream GitHub release pinned in `pin.json`. It does not
vendor the archive bytes; Bazel fetches them at build time from the pinned URL
and verifies both the archive and the extracted binary against `pin.json`.

## Supported entrypoint

The only supported consumer entrypoint is `//third_party/nativelink:nativelink`.
That alias selects the pinned binary on supported platforms and fails at
analysis time everywhere else. `@nativelink//:nativelink_bin` is the external
implementation detail and must not be depended on directly.

`:nativelink` is tagged `manual`, so wildcard builds such as `bazel build //...`
skip it (and therefore do not fail on unsupported hosts). Build it explicitly
(`bazel build //third_party/nativelink:nativelink`) or via `bazel run //tools:verify`.
The platform caveat above still applies: on unsupported hosts the alias fails
at analysis time when built explicitly.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
`binary_sha256`, and `strip_prefix` together. `sha256` pins the release
tarball; `binary_sha256` pins the extracted binary named by `binary`. This
release's archive has no top-level directory, so `strip_prefix` is explicitly
empty. There is no overlay file: the module extension constructs the external
`BUILD.bazel` in code from `pin.json`. Its generator emits a `native_binary`
whose `src` and `out` are the pin-derived `binary`, so the exported target is
structurally identical to the hash-verified file. Only linux/aarch64 is
currently pinned; add a platform-specific pin before consuming nativelink on
another host. After editing the pin, rerun `bazel test //third_party/...` (or
`bazel run //tools:verify`) and rebuild the alias to confirm the new hashes and pin are
consistent.

## License and provenance

NativeLink v1.10.3 is source-available under the Functional Source License 1.1
with an Apache 2.0 future grant (`FSL-1.1-Apache-2.0`), and parts of the binary
are under the Business Source License 1.1. See `LICENSE`, `NOTICE`, and
`THIRD_PARTY_NOTICES.md` for details and provenance.
