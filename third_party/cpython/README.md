# cpython

This package pins and downloads a prebuilt **statically linked CPython 3.15.2**
binary distribution for linux/aarch64 from the
[`astral-sh/python-build-standalone`](https://github.com/astral-sh/python-build-standalone)
release `20261201`, as recorded in `pin.json`. It does not vendor the archive
bytes; Bazel fetches them at build time from the pinned URL.

The archive is the `musl-lto+static-full` layout with a top-level `python/`
directory containing `build/` and `install/`. `strip_prefix` selects
`python/install`, so the fetched external repository contains that relocatable
install tree. The interpreter is `bin/python3.15`.

The fetch verifies the archive against `sha256`, verifies the extracted
interpreter against `binary_sha256`, strips the interpreter with
`//third_party/llvm-strip:strip --strip-all`, and verifies the result against
`stripped_binary_sha256`. The pinned LLVM minimal toolchain provides the strip
tool; no host strip is used.

The fetched standard library is pruned at fetch time to the Option C allowlist:
the top-level files under `lib/python3.15/` are kept, and only the 32 retained
top-level package directories are kept. The excluded categories are physically
absent from the fetched repository: `config-*`, `test`, `site-packages`,
`ensurepip`, `idlelib`, `tkinter`, `turtledemo`, `pydoc_data`, and `profiling`.

The interpreter is statically linked against musl libc: it has no `PT_INTERP`
program interpreter and no `DT_NEEDED` library dependencies. It runs in a
scratch image without glibc, a dynamic loader, or `/lib` runtime libraries.

## Supported targets

The supported in-repo targets are:

- `//third_party/cpython:interpreter` — the stripped interpreter filegroup. It
  backs the `py_runtime` interpreter in `//toolchains` and the
  `interpreter_pkg` packaging target.
- `//third_party/cpython:runtime_files` — the interpreter plus the retained
  standard library, for Bazel-run Python. It backs `py_runtime.files` in
  `//toolchains`.
- `//third_party/cpython:stdlib` — the retained standard library under
  `lib/python3.15/`. It backs the `stdlib_pkg` packaging target.
- `//third_party/cpython:cpython_runtime_tar` — the OCI runtime tar assembled
  from `interpreter_pkg` and `stdlib_pkg`. It packages the interpreter at
  `/usr/bin/python3.15` and the standard library under
  `/usr/lib/python3.15/...`, and is consumed by the OCI image and the image and
  mount tests.

The packaging targets `interpreter_pkg` and `stdlib_pkg` are the internal
building blocks for `cpython_runtime_tar`. The generated targets under
`@cpython//` (`interpreter`, `stdlib`, `runtime_files`) are implementation
details; consumers use the `//third_party/cpython:` aliases.

With the `/usr/bin/python3.15` and `/usr/lib/python3.15/...` layout, no
`PYTHONHOME` is required.

All in-repo aliases are tagged `manual`, so wildcard builds such as
`bazel build //...` skip them.

## Platform support

Only linux/aarch64 is pinned. The retained aliases `select` on a linux/aarch64
`config_setting` and fall through to `:unsupported_platform`, which fails at
analysis time with a descriptive message on any other host/target. The aliases
are tagged `manual` so wildcard builds skip them; explicit builds still resolve
the select and enforce the gate. Add a platform-specific pin and extend the
select before consuming this package on a new platform.

The verification path is the targeted tests:

- `//toolchains:python_version_test` — exercises the Bazel Python runtime.
- `//core:opencode_image_test` — verifies the image contains the CPython
  runtime at its packaged paths.
- `//core:opencode_mount_test` — verifies the mounted-image runtime.

The image and mount tests require `bwrap` and unprivileged user namespaces on a
linux/aarch64 host.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `asset`, `sha256`, `binary`,
`binary_sha256`, `stripped_binary_sha256`, and `strip_prefix` together.
`version` is `<cpython-version>+<release>`; `upstream` is the
python-build-standalone release asset URL; `asset` must be the basename of
`upstream`; `sha256` pins the tarball; `binary` is the interpreter basename
inside `bin/`; `binary_sha256` pins the extracted upstream interpreter;
`stripped_binary_sha256` pins the interpreter after stripping; and
`strip_prefix` is the archive install directory (`python/install`).

If a new CPython version adds a top-level stdlib package, add it to
`_STDLIB_PACKAGES` and to both the `stdlib` and `runtime_files` glob lists in
`_render_build_file` in `cpython-module-extension.bzl` (and extend that
function's format argument tuple accordingly); otherwise the new directory is
pruned and omitted from the generated globs. The verifier requires the
`_render_build_file` template to remain statically evaluable, so those glob
literals cannot be derived from `_STDLIB_PACKAGES` at load time.

The asset filename contains a literal `+`. The pinned `upstream` uses the raw
`+` (GitHub accepts it and it avoids a `%2B` versus asset-name mismatch), and
`asset` must match the URL basename literally. Each release publishes a
`SHA256SUMS` file alongside the assets. Verify the archive hash before
committing:

```sh
curl -fsSL '<upstream>' | sha256sum
```

That value must equal `sha256`. Verify the extracted interpreter hash by
extracting the archive and hashing `python/install/bin/<binary>`:

```sh
tar --zstd -xf <asset> && sha256sum python/install/bin/python3.15
```

That value must equal `binary_sha256`. To compute the stripped hash, strip a
copy with the pinned LLVM minimal `llvm-strip` binary from the fetched
`llvm-toolchain-minimal-linux-arm64` repository (not an arbitrary host
`llvm-strip`) and hash the result:

```sh
cp python/install/bin/python3.15 python3.15.stripped
llvm-strip --strip-all python3.15.stripped && sha256sum python3.15.stripped
```

That value must equal `stripped_binary_sha256`. There is no overlay file: the
module extension constructs the external `BUILD.bazel` in code from `pin.json`.
After editing the pin, rerun `bazel run //tools:verify` (and the targeted
verification tests) to confirm the new hashes and pin are consistent.

The module extension is intentionally stricter than `third_party/verifier.go`:
it always requires `binary` and a non-empty `strip_prefix`, while the repo
verifier treats those as optional for non-source-only pins. The extension is the
stricter contract, so a pin must supply both to load here even if it would pass
`third_party_verification`.

## Runtime notes

Run the interpreter from the extracted tree with `PYTHONDONTWRITEBYTECODE=1`:
`PYTHONDONTWRITEBYTECODE=1 <tree>/bin/python3.15`. Without it, importing the
standard library writes `__pycache__/*.pyc` into the fetched external repo,
which makes Bazel warn that the repository was modified externally and will be
refetched, and fails outright when the runfiles tree is read-only. Treat the
fetched tree and runfiles as read-only and do not mutate them.

## Reproducibility

The pinned `sha256` turns any upstream change into a loud fetch failure rather
than silent corruption, `binary_sha256` pins the exact interpreter extracted
from the archive, and `stripped_binary_sha256` pins the stripped artifact.
Stripping uses the pinned LLVM minimal toolchain, so the stripped hash depends
on that tool's output; update `stripped_binary_sha256` if the toolchain changes
the result. If long-term reproducibility is required, vendor the archive or
mirror it in controlled storage and update `upstream`/`sha256` together.

## License and provenance

CPython is licensed under the PSF License Agreement. The binary distribution is
built by python-build-standalone, which is the build provenance for the
interpreter and standard library. `LICENSE` is extracted verbatim from
`python/install/lib/python3.15/LICENSE.txt` in the pinned archive. See `NOTICE` for
provenance and `THIRD_PARTY_NOTICES.md` for the license acknowledgements.

The upstream archive contains `pip`/`site-packages` and Tcl/Tk support files,
but this package prunes `site-packages`/`ensurepip` and does not package those
components or Tcl/Tk in the image; their license files do not ship here.

The `musl-lto+static-full` interpreter statically links musl libc and embeds
OpenSSL, zlib, expat, libmpdec, and libffi. The fetched tree still contains
Tcl/Tk support files under `lib/` outside `lib/python3.15/` (`tcl9/`,
`tcl9.0/`, `tk9.0/`, `itcl4.3.8/`, `thread3.0.6/`), which are not packaged in
the image. The upstream `lib/python3.15/LICENSE.txt` contains no license text
for those components, so the archive does not carry their licenses. Their terms
remain upstream's and must be consulted from the respective projects or
python-build-standalone's release licensing information (or vendored separately
if redistribution compliance requires it).
