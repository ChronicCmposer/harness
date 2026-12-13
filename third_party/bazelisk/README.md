# bazelisk

This package pins and downloads the prebuilt `Bazelisk v1.31.0` release
executable from the upstream GitHub release pinned in `pin.json`. Bazelisk
publishes raw executables, not archives, so there is no `strip_prefix` and no
extraction step.

It does not vendor the binary bytes; Bazel fetches them at build time from the
pinned URL and verifies each raw executable against `pin.json` with
`ctx.download(sha256 = ...)` before it is made executable.

## Supported entrypoint

The only supported consumer entrypoint is `//third_party/bazelisk:bazelisk`.
That alias selects the pinned binary for the host platform and fails at
analysis time everywhere else. `@bazelisk_<platform>//:bazelisk_bin` is the
external implementation detail and must not be depended on directly.

`:bazelisk` is tagged `manual`, so wildcard builds such as `bazel build //...`
skip it (and therefore do not fail on unsupported hosts). Build it explicitly
(`bazel build //third_party/bazelisk:bazelisk`) or via `bazel run //tools:verify`. On an
unsupported host the alias still fails at analysis time when built explicitly.

## Platform support

This package ships a single pin, `pin.json` (linux arm64), read only by the
module extension:

| Platform | Pin | External repo |
| --- | --- | --- |
| linux arm64 | `pin.json` | `@bazelisk_linux_aarch64` |

The pin is private to the extension; `MODULE.bazel` declares only
`bazelisk.archive(name = "bazelisk_linux_aarch64")` and never references the
pin file. Any other host/target is unsupported and fails at analysis with the
descriptive `unsupported_platform` message. To add a platform, add its pin, a
`config_setting`, a `select` branch, and a matching `archive` tag + `use_repo`
entry together.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
and `binary_sha256` together. The asset is a raw executable, so
`sha256` is the executable's hash, `sha256 == binary_sha256`,
`binary == asset`, and `asset` must be the basename of `upstream`. Verify the
release hash before committing:

```sh
curl -fsSL https://github.com/bazelbuild/bazelisk/releases/download/v1.31.0/bazelisk-linux-arm64.sha256
```

There is no overlay file: the module extension constructs the external
`BUILD.bazel` in code from the pin. Its generator emits a `native_binary` whose
`src` and `out` are the pin-derived binary, so the exported target is
structurally identical to the hash-verified file. After editing a pin, rerun
`bazel test //third_party:third_party_verification` (or `bazel run //tools:verify`) and
rebuild the alias to confirm the new hashes and pin are consistent.

## Runtime behavior

This repository's `.bazelversion` pins Bazel 9.3.3. Bazelisk resolves which
Bazel to download at runtime; `USE_BAZEL_VERSION` takes precedence over
`.bazelversion`, as upstream documents.

## Airgapped / offline builds

The Bazelisk binaries are fetched like any other Bazel repository, so
`--distdir` and `--repository_cache` can supply them from local storage. The
Bazel distribution that Bazelisk downloads at runtime is separate: point it at
a mirror with `BAZELISK_BASE_URL`, override the format with
`BAZELISK_FORMAT_URL`, and pin the download with `BAZELISK_VERIFY_SHA256`.

## License and provenance

Bazelisk v1.31.0 is Apache-2.0, Copyright The Bazel Authors. `LICENSE` is
copied verbatim from the upstream repository at the `v1.31.0` tag. Upstream has
no `NOTICE` file; the local `NOTICE` records provenance only. See
`THIRD_PARTY_NOTICES.md` for the Go modules embedded in Bazelisk and a note
that the downloaded Bazel binary is separately Apache-2.0.
