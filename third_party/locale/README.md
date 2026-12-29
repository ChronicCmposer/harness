# locale

Minimal locale data for the `opencode_image`. The image needs an
`en_US.UTF-8` locale archive so glibc, Bash, Bun, Java/Bazel, and mounted
plugins see a UTF-8 locale instead of falling back to C/POSIX.

Pinned Debian bookworm packages (`pin.json` is the source of truth; both are from the Debian security pool):

| Package | Version | Supplies |
| --- | --- | --- |
| `locales` | `2.36-9+deb12u15` | glibc locale sources and `UTF-8.gz` charmap |
| `libc-bin` | `2.36-9+deb12u15` | `localedef` matching the image's glibc 2.36 |

`locale-module-extension.bzl` downloads each `.deb`, verifies its SHA-256, and
unpacks it with `dpkg-deb -x`. The generated BUILD exposes the locale sources,
charmap, and `localedef` binary.

`locale-archive.bzl` runs the Go generator (`generate.go`) to:

1. decompress `UTF-8.gz` into a temporary charmap file;
2. invoke the pinned `localedef` through the pinned glibc loader and `libc.so.6`;
3. emit `/usr/lib/locale/locale-archive` with only `en_US.UTF-8`.

The Go tool sets `LC_ALL=C` for the generator itself, independent of the host
locale. The resulting archive is matched to the image's pinned glibc 2.36,
which is important because glibc locale archive format is version-sensitive.

`//core:opencode_rootfs` maps the generated archive to
`/usr/lib/locale/locale-archive`; `//core:opencode_image` declares
`LANG=en_US.UTF-8` and `LC_ALL=en_US.UTF-8`.

Host tooling: fetching requires `dpkg-deb` at repository-rule time. The Go
generator runs `localedef` from the pinned package using the pinned glibc
loader and library path.

Licensing: the Debian `locales` and `libc-bin` packages are part of glibc
(LGPL-2.1-or-later; tools also carry GPL-2.0-or-later). See `NOTICE`.
