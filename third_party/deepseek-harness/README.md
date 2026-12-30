# deepseek-harness

This package pins and downloads the prebuilt `deepseek-harness` linux-arm64
runtime from the PyPI wheel pinned in `pin.json`. It does not vendor the wheel
bytes; Bazel fetches the wheel at build time from the pinned URL and verifies
both the wheel and the extracted binary against `pin.json`. The upstream
GitHub releases (`deepseek-ai/deepseek-harness`) publish no assets, so the
compiled distribution comes from PyPI.

## Name collisions (read this first)

Several unrelated projects share these names. Only the artifacts below are the
real DeepSeek Harness:

- The npm package `deepseek-harness` is a placeholder and is **not** this
  project.
- The PyPI project `deepseek-harness` is unrelated. The real Python artifact is
  `deepseek-harness-runtime-bin`, and the real CLI package is
  `@deepseek-ai/dsh`.
- The wheel consumed here is `deepseek-harness-runtime-bin` (PEP 440
  spelling), which is the same release as the binary's hyphenated version
  string; both are recorded in `pin.json`.

## Supported entrypoint

The only supported consumer entrypoint is
`//third_party/deepseek-harness:deepseek-harness`. That alias selects the pinned
binary on supported platforms and fails at analysis time everywhere else.
`@deepseek_harness//:deepseek_harness_bin` is the external implementation
detail and must not be depended on directly.

`:deepseek-harness` is tagged `manual`, so wildcard builds such as
`bazel build //...` skip it (and therefore do not fail on unsupported hosts).
Build it explicitly (`bazel build //third_party/deepseek-harness:deepseek-harness`)
or via `bazel run //tools:verify`. The platform caveat above still applies: on
unsupported hosts the alias fails at analysis time when built explicitly.

## Platform support

Only linux/aarch64 is pinned, and the wheel is built for glibc / manylinux
2.28 or newer. musl-based linux/aarch64 (e.g. Alpine) is not supported because
the pinned wheel is manylinux/glibc, even on aarch64. Other platforms must fail
at analysis with the descriptive `unsupported_platform` message; add a
platform-specific pin before consuming deepseek-harness elsewhere.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
`binary_sha256`, and `strip_prefix` together. `sha256` pins the wheel;
`binary_sha256` pins the extracted
`deepseek-harness-sdk-runtime-linux-arm64` binary. `asset` must be the basename
of `upstream` (ignoring any `?query`), and `strip_prefix` must be present and a
relative POSIX path. The `binary` field names the file inside the wheel after
`strip_prefix`; it must be a bare filename containing only `[A-Za-z0-9._-]`
(no path separators, whitespace, quotes, or `#`). There is no overlay file:
the module extension constructs the external `BUILD.bazel` in code from
`pin.json`. Its generator emits a `native_binary` whose `src` and `out` are the
pin-derived `binary`, so the exported target is structurally identical to the
hash-verified file. The
`deepseek-harness-sdk-runtime-linux-arm64-rg` sidecar plus
`linux-arm64/downloads.json` manifest are kept in the external repo as runfiles
data.

## License and provenance

deepseek-harness is MIT-licensed. `LICENSE` and
`THIRD_PARTY_NOTICES.md` are taken verbatim from the pinned wheel's
`dist-info/licenses/`. See `NOTICE` for provenance details, including the
embedded Node runtime and ripgrep sidecar.
