# bubblewrap

This package pins Debian bookworm arm64 `bubblewrap` and its minimal shared
library closure (`libcap2`, `libselinux1`, `libpcre2-8-0`). Bazel fetches the
pinned `.deb` packages at build time, verifies each archive against `pin.json`,
extracts them, verifies and strips the `bwrap` binary, and generates the
external `@bubblewrap` repository's `BUILD.bazel`.

## Supported entrypoint

The only supported consumer label is `//third_party/bubblewrap:runtime`. It
selects `@bubblewrap//:runtime` on linux/aarch64 and fails at analysis time
everywhere else. `:runtime` is tagged `manual`, so wildcard builds such as
`bazel build //...` skip it on unsupported hosts.

## Prebuilt pin

`pin.json` is the single source of truth for the Debian packages; it records
the pinned package versions, URLs, archive hashes, `binary_path`,
`binary_sha256`, and `stripped_binary_sha256`. The closure covers bubblewrap
plus its minimal shared-library closure (libcap2, libselinux1, and
libpcre2-8-0 supplying `libcap.so.2`, `libpsx.so.2`, `libselinux.so.1`, and
`libpcre2-8.so.0`).

`bubblewrap-module-extension.bzl` exposes the `bubblewrap` module extension
used in `MODULE.bazel`. It extracts the verified packages into the external
repository, verifies the binary digest, strips `bwrap` with
`//third_party/llvm-strip:strip`, verifies the stripped digest, and generates
`BUILD.bazel` with a public `runtime` filegroup.

## Runtime integration

`//tools/bwrap` is a Go wrapper that executes the pinned `bwrap` binary with
its bundled shared-library directory added to `LD_LIBRARY_PATH`. The OpenCode,
mount, and Playwright image tests depend on `//tools/bwrap` instead of a host
`bwrap` installation; the runtime is not installed in the deployed images.

## Bumping the pin

Edit `pin.json` and update every package version, URL, and sha256 together,
along with `binary_path`, `binary_sha256`, and `stripped_binary_sha256`.

## License and provenance

bubblewrap is LGPL-2.1-or-later (see `LICENSE` and `NOTICE`). See the
upstream repository (https://github.com/containers/bubblewrap) and the Debian
packages for full source and license provenance.
