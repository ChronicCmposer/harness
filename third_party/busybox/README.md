# busybox

This package source-vendors the BusyBox source tree at
[`git.busybox.net/busybox`](https://git.busybox.net/busybox), tracking the
1.38.0 release. It does not check in the source bytes; Bazel fetches the pinned
source tarball at build time from the URL and sha256 in `pin.json`, strips the
archive's top-level directory, and generates the external repo's
`BUILD.bazel` from the module extension in `busybox-module-extension.bzl`.

This is a **source-only** dependency. The extension does not build or install a
BusyBox binary; it exposes the extracted source tree and the shipped defconfig
examples so downstream Bazel targets can reference them.

## Supported entrypoints

- `//third_party/busybox:busybox` — an alias for the generated
  `@busybox//:busybox` `filegroup` containing the full, stripped BusyBox source
  tree. Depend on the alias, not on `@busybox//` directly.
- `//third_party/busybox:configs` — an alias for the generated
  `@busybox//:configs` `filegroup` whose `srcs` are the shipped `configs/**`
  defconfig examples (for example `configs/android_defconfig`). This is the
  source configuration surface, not a built binary. Depend on the alias, not on
  `@busybox//` directly.

## Platform support

BusyBox's source archive is pure source and platform-independent. The source
tarball is the same everywhere, so there is no platform gating, no
per-platform pin, and no `busybox-platform.bzl`. A BusyBox binary would be
Linux-oriented, but building one is out of scope for this package.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`,
`source_only`, and `strip_prefix` together. `version` is the BusyBox release;
`upstream` is the `busybox.net` source tarball URL; `asset` must be the basename
of `upstream`; and `strip_prefix` is the archive's top-level directory
(`busybox-<version>`). Verify the archive hash before committing:

```sh
curl -fsSL <upstream> | sha256sum
```

That value must equal `sha256`; `sha256` is the archive (tarball) hash. This is
a source-only dependency, so set `"source_only": true` and **omit**
`binary_sha256` (there is no extracted binary to hash). Do not set `binary`
either: the verifier rejects a `source_only` pin that also carries `binary`.
There is no overlay file: the module extension constructs the external
`BUILD.bazel` in code from `pin.json`. After editing the pin, rerun
`bazel test //third_party/...` (or `tools/verify.sh`) and rebuild the alias to
confirm the new hash and pin are consistent.

## Reproducibility

The pinned `sha256` turns any upstream change into a loud fetch failure rather
than silent corruption. If long-term reproducibility is required, vendor the
archive or mirror it in controlled storage and update `upstream`/`sha256`
together.

## License and provenance

BusyBox is licensed under the GNU General Public License, version 2 only
(GPL-2.0-only). `LICENSE` is copied verbatim from the root of the upstream
source archive. The bundled bzip2 applet is separately licensed under a
BSD-style license; see `THIRD_PARTY_NOTICES.md` for that acknowledgement and
`NOTICE` for BusyBox provenance.
