# bun

This package pins the Bun 1.4.4 linux/aarch64 glibc release archive from
`oven-sh/bun` as recorded in `pin.json`. It does not vendor the archive bytes;
Bazel downloads the release zip from the pinned URL, verifies `sha256`, extracts
it with Bazel-native extraction, and re-downloads the extracted binary from its
local file path with `binary_sha256` verification. No shell, host unzip/tar, or
network access is used inside a build action.

The pinned artifact is `bun-linux-aarch64.zip` from
https://github.com/oven-sh/bun/releases/tag/bun-v1.4.4, whose SHA-256 matches
the official `SHASUMS256.txt`:

- archive SHA-256: `baa6bb36f51d6e58561e02bbea825038a9df454f673d6d776e8bbf86f8c7850e`
- extracted `bun-linux-aarch64/bun` SHA-256: `354c2b049c716aca07b2e5cddb887928ac58950675d1258bb6312083917793b6`

## Targets and toolchain

- `//third_party/bun:bun_bin` is the public runnable Bun binary alias backed by
  the generated external `@bun//:bun_bin` target.
- `//third_party/bun:toolchain_type` is the Bun execution toolchain type.
- `//third_party/bun:bun_linux_aarch64` is the registered toolchain. Its
  `exec_compatible_with` is limited to `@platforms//os:linux` and
  `@platforms//cpu:aarch64`, so it matches the repository's linux/aarch64 exec
  platforms without constraining the target platform.
- `bun_toolchain` returns `ToolchainInfo(bun = ctx.executable.bun)`.
- `//third_party/bun:bun_version_smoke` resolves the toolchain from a Bazel
  action, runs `bun --version` in the sandbox, and asserts output `1.4.4`. Its
  output file contains the observed version.

Verify the pin, generated repository, and toolchain with:

```sh
bazel build //third_party/bun:bun_bin //third_party/bun:bun_version_smoke
bazel test //third_party:verify_bun --nocache_test_results
```

## glibc execution tool vs musl target

Bun runs on the execution host/toolchain, which is glibc linux/aarch64, so this
package pins the glibc asset `bun-linux-aarch64.zip`. The musl Bun asset
(`bun-linux-aarch64-musl.zip`) is intentionally not pinned because the host has
no `/lib/ld-musl-aarch64.so.1` dynamic loader for it. The repository's target
output remains statically linked musl; only the Bun build tool executes on the
glibc exec platform.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
`binary_sha256`, and `strip_prefix` together, and update `expected_version` in
`BUILD.bazel`. Verify the archive hash against the release's official
`SHASUMS256.txt` and the extracted binary hash against the archive contents.

## License and provenance

Bun 1.4.4 is MIT-licensed; its upstream `LICENSE.md` (copied verbatim as
`LICENSE`) records the statically linked JavaScriptCore/WebKit and library
licenses. The local `NOTICE` records archive and binary provenance.
