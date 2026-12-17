# Third-party notices: cpython

This package pins the prebuilt **CPython 3.15.2** binary distribution from
[`astral-sh/python-build-standalone`](https://github.com/astral-sh/python-build-standalone)
release `20261201`.

## License

CPython is distributed under the PSF License Agreement. The full text is in
`LICENSE`, extracted verbatim from `python/install/lib/python3.15/LICENSE.txt`
inside the pinned archive.

## Bundled components

The upstream archive is a complete, relocatable CPython install. It contains
the CPython standard library, the CPython license text at
`lib/python3.15/LICENSE.txt`, and an upstream `pip` with its vendored
dependencies (with their own license files in the archive's site-packages
metadata and vendor directories). This package prunes `site-packages` and
`ensurepip` and does not expose or package that upstream `pip`/vendored content
or its license files in the runtime or image. Upstream is authoritative for
those terms.

The `musl-lto+static-full` interpreter is statically linked against musl libc
and statically embeds third-party code:

- musl libc
- OpenSSL
- zlib
- expat
- libmpdec
- libffi

In addition, Tcl/Tk support files are present under `lib/` in the fetched tree
(`tcl9/`, `tcl9.0/`, `tk9.0/`, `itcl4.3.8/`, and `thread3.0.6/`), but they are
not packaged in the image.

The upstream `lib/python3.15/LICENSE.txt` contains no license text for those
components, so the archive does not carry their licenses. Their license terms
are upstream's and must be consulted from the respective projects or from
python-build-standalone's release licensing information; vendor them separately
if redistribution compliance requires it. This package does not claim those
texts are present in the archive.

The interpreter and standard library are built and packaged by
python-build-standalone, which is the build provenance for this binary
distribution. Their build inputs are not vendored into this repository; see the
release notes and `SHA256SUMS` at the release URL recorded in `NOTICE`.

This package does not restate or reinterpret those licenses; consult the
corresponding files in the extracted archive (where present) or upstream for the
exact terms.
