# browse

This package pins and downloads the native linux-arm64 `browse v0.5.1` binary
published as the npm package `@opencode/browse-linux-arm64@0.5.1`. It does not
build Browse from source or vendor the archive bytes; Bazel fetches the pinned
npm tarball at build time and verifies both the archive and the extracted
binary against `pin.json`.

## Supported entrypoint

The only supported consumer entrypoint is `//third_party/browse:browse`. That
alias selects `@browse//:browse_bin` on linux/aarch64 and fails at analysis time
everywhere else. `@browse//:browse_bin` is the external implementation detail
and must not be depended on directly.

`:browse` is tagged `manual`, so wildcard builds such as `bazel build //...`
skip it (and therefore do not fail on unsupported hosts). Build it explicitly
(`bazel build //third_party/browse:browse`) or via `bazel run //tools:verify`.
The platform caveat above still applies: on unsupported hosts the alias fails
at analysis time when built explicitly.

## Prebuilt pin

`pin.json` is the single source of truth for the release archive:

- version `0.5.1`, asset `browse-linux-arm64-0.5.1.tgz`, owner/repo
  `anomalyco/browse`;
- upstream
  `https://registry.npmjs.org/@opencode/browse-linux-arm64/-/browse-linux-arm64-0.5.1.tgz`;
- archive sha256
  `88bb50c73d80fe380b2730d3aa42b1707e8c7f85e27a7d165c5fde2cf98f5ea3`;
- extracted binary `browse` with binary sha256
  `7b76fe774d8798b5aad465d01f2b43e48d8c21d6bba4cd7d56bef55070a6b442`;
- `strip_prefix` `package/bin` (the npm tarball stores the binary at
  `package/bin/browse` and the license at `package/LICENSE`).

`browse-module-extension.bzl` exposes the `browse` module extension used in
`MODULE.bazel`. It downloads and extracts the verified npm tarball, verifies
the extracted binary sha256 against `pin.json`, and generates the external
`@browse` repository's `BUILD.bazel` with a `native_binary` named `browse_bin`
whose `src` and `out` are the pin-derived `browse` binary.

Only linux/aarch64 is currently pinned; the published binary targets
linux/arm64 glibc and dynamically needs `libm`, `libc`, `libpthread`, and
`libdl`, which the OpenCode image's glibc userland provides.

## Runtime integration

The OpenCode image installs the binary at `/bin/browse` and the canonical
OpenCode config (`core/opencode.jsonc`) launches it as the local stdio MCP
server `["/bin/browse", "mcp"]`. `browse mcp` starts the relay on demand.
`deploy` stages `config/browse/config.json` with `"hostname": "0.0.0.0"` under
the existing `/config` mount so the browser extension can reach the container
relay's extension link on port `19988`; the relay's HTTP API remains bound to
`127.0.0.1`. The relay token is created at runtime under the existing `/data`
mount (`/data/browse/relay-token`) and pairing state under `/state/browse`.
No external Browse relay or host-side Browse binary is used.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
`binary_sha256`, and `strip_prefix` together. `sha256` pins the npm tarball;
`binary_sha256` pins the extracted binary named by `binary`. There is no
overlay file: the module extension constructs the external `BUILD.bazel` in
code from `pin.json`. Update this README, `NOTICE`, and the Browse pin fixture
in `third_party/verifier_test.go` alongside the pin.

## License and provenance

browse v0.5.1 is MIT-licensed (see `LICENSE` and `NOTICE`). See the upstream
repository (https://github.com/anomalyco/browse) for the full source and
release provenance.
