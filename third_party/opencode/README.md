# opencode

This package pins and downloads the prebuilt `opencode v2.4.5` linux-arm64
binary from the upstream GitHub release pinned in `pin.json`. It does not
vendor the archive bytes; Bazel fetches them at build time from the pinned URL
and verifies both the archive and the extracted binary against `pin.json`.

## Supported entrypoint

The only supported consumer entrypoint is `//third_party/opencode:opencode`.
That alias selects the pinned binary on supported platforms and fails at
analysis time everywhere else. `@opencode//:opencode_bin` is the external
implementation detail and must not be depended on directly.

`:opencode` is tagged `manual`, so wildcard builds such as `bazel build //...`
skip it (and therefore do not fail on unsupported hosts). Build it explicitly
(`bazel build //third_party/opencode:opencode`) or via `bazel run //tools:verify`. The
platform caveat above still applies: on unsupported hosts the alias fails at
analysis time when built explicitly.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
and `binary_sha256` together. `sha256` pins the release tarball; `binary_sha256`
pins the extracted binary named by `binary`. There is no overlay file: the
module extension constructs the external `BUILD.bazel` in code from `pin.json`.
Its generator emits a `native_binary` whose `src` and `out` are the
pin-derived `binary`, so the exported target is structurally identical to the
hash-verified file. Only linux/aarch64 is currently pinned; add a
platform-specific pin before consuming opencode on another host.

## License and provenance

opencode v2.4.5 is MIT-licensed. See `LICENSE` and `NOTICE` for details and
provenance.
