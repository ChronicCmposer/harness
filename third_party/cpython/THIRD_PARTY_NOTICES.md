# Third-party notices: cpython

This package pins the prebuilt **CPython 3.15.2** binary distribution from
[`astral-sh/python-build-standalone`](https://github.com/astral-sh/python-build-standalone)
release `20261201`.

## License

CPython is distributed under the PSF License Agreement. The full text is in
`LICENSE`, extracted verbatim from `python/lib/python3.15/LICENSE.txt` inside
the pinned archive.

## Bundled components

The extracted tree is a complete, relocatable CPython install. It includes the
CPython standard library, the CPython license text at
`lib/python3.15/LICENSE.txt`, and a bundled `pip` with its vendored
dependencies. Those vendored components carry their own license files inside
the extracted tree, for example under
`lib/python3.15/site-packages/pip-*.dist-info/licenses/` and
`lib/python3.15/site-packages/pip/_vendor/**/LICENSE*`. Upstream is
authoritative for those terms.

The `install_only_stripped` interpreter also statically embeds third-party code:

- OpenSSL
- zlib
- expat
- libmpdec
- libffi

In addition, Tcl/Tk and their extensions are redistributed as shared libraries
in the archive under `lib/`, specifically `lib/libtcl9.0.so`,
`lib/libtcl9tk9.0.so`, `lib/itcl4.3.8/`, and `lib/thread3.0.6/`.

The shipped `lib/python3.15/LICENSE.txt` contains no license text for those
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
