# cpython

This package pins and downloads a prebuilt **statically linked CPython**
binary distribution for linux/aarch64 from
[`astral-sh/python-build-standalone`](https://github.com/astral-sh/python-build-standalone),
as recorded in `pin.json`. It does not vendor the archive
bytes; Bazel fetches them at build time from the pinned URL.

The archive is the `musl-lto+static-full` layout with a top-level `python/`
directory containing `build/`, `install/`, `licenses/`, and `PYTHON.json`.
`strip_prefix` selects `python/install`, so the fetched external repository
contains that relocatable install tree. The interpreter basename under `bin/`
is recorded in `pin.json`.

The fetch verifies the archive against `sha256`, verifies the extracted
interpreter against `binary_sha256`, strips the interpreter with
`//third_party/llvm-strip:strip --strip-all`, and verifies the result against
`stripped_binary_sha256`. The pinned LLVM minimal toolchain provides the strip
tool; no host strip is used.

Two additional `download_and_extract` calls use the same pinned URL and
`sha256` to select the upstream build tree's `python/build/lib` static
libraries and `python/build/Modules/_hacl` objects into `build_libs/`. The
static `libpython` archive references the same third-party libraries
and HACL* objects that the upstream static interpreter links (OpenSSL, zlib,
expat, bzip2, lzma, zstd, sqlite3, libmpdec, libffi, ncursesw, panelw,
libedit, Berkeley DB, libuuid, Tcl/Tk, Xft/Xrender/fontconfig/freetype, X11/Xau/xcb),
and those files are not inside the `python/install` prefix. Bazel's repository-rule extraction handles
`.tar.zst` without host `tar`, `unzip`, `curl`, `patch`, or shell tools.

The fetched standard library is pruned at fetch time to the Option C allowlist:
the top-level files under the versioned `lib/python3.<minor>/` directory are
kept, only the 32 retained top-level package directories are kept, and the
versioned config directory (`config-3.<minor>-*`) is preserved so the real
`libpython3.<minor>.a` archive and the `lib/libpython3.<minor>.a` symlink stay
valid. `include/python3.<minor>` is preserved for the C-API headers. The excluded
categories are physically absent from the fetched repository: `test`,
`site-packages`, `ensurepip`, `idlelib`, `tkinter`, `turtledemo`, `pydoc_data`,
and `profiling`. The preserved config directory is available to the
`libpython` target but is not included in `:stdlib` or `:runtime_files`.

The embedded stdlib archive (`:stdlib_archive`) packages the retained Python
standard-library sources from `:stdlib` into a single deterministic zip. It
contains the runtime-required modules (`encodings`, `importlib`, `os`, `io`,
`json`, `ast`, `traceback`, and their internal helpers) and the retained
allowlisted packages. Non-Python files (license text, build metadata, config
files, activation scripts, `lib-dynload`), the config directory, bytecode
caches, and globally denied pure-Python modules are excluded. The excluded
globally denied paths are `pickle.py`, `shelve.py`, `pickletools.py`,
`zipimport.py`, `_compat_pickle.py`, `multiprocessing/**`, and `ctypes/**`;
`marshal.py` and `math.py` are also rejected by policy because `marshal` and
`math` are built-in C modules with no stdlib source file. `importlib` is
retained because interpreter startup requires it internally and is exposed to
user code through a policy-checking `import_module` facade in the restriction
layer; the full `importlib.util` submodule is also exposed, while the other
submodules remain denied. Non-allowlisted
stdlib sources that remain in the pruned tree are not a security boundary:
the Phase 5 import gate and audit hook enforce the user-visible allowlist and
denylist at runtime.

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
- `//third_party/cpython:stdlib` — the retained standard library under the
  versioned `lib/python3.<minor>/` directory. It backs the `stdlib_pkg`
  packaging target.
- `//third_party/cpython:python_headers` — the generated
  `@cpython//:python_headers` `cc_library` with
  `hdrs = glob(["include/python3.<minor>/**"])` and
  `includes = ["include/python3.<minor>"]`, so C/C++/Rust consumers include
  `"Python.h"` directly.
- `//third_party/cpython:libpython` — the generated `@cpython//:libpython`
  `cc_library` (`linkstatic = True`) wrapping the `cc_import` of the pinned
  `lib/libpython3.<minor>.a`, `:python_headers`, the HACL* object import, and
  `cc_import` targets for the `build_libs/` static dependency archives:
  `libssl`, `libcrypto`, `libz`, `libexpat`, `libbz2`, `liblzma`, `libzstd`,
  `libsqlite3`, `libmpdec`, `libffi`, `libncursesw`, `libpanelw`, `libedit`,
  `libdb`, `libuuid`, versioned `libtcl`/`libtcltk`, `libXft`, `libXrender`,
  `libfontconfig`, `libfreetype`, `libX11`, `libxcb`, and `libXau`.
- `//third_party/cpython:libpython_smoke_test` — the hermetic link+run smoke
  `cc_test` (`linkstatic = True`) depending on `:libpython` and
  `:python_headers`, with `:stdlib` as test data. It derives the runfiles
  stdlib root from `TEST_SRCDIR` into `PYTHONHOME`, sets
  `PYTHONDONTWRITEBYTECODE=1` and `PYTHONNOUSERSITE=1`, calls
  `Py_InitializeEx(0)`, asserts the pinned CPython version tuple
  (`sys.version_info[:3]`) and a computation result through
  `PyRun_SimpleString`, prints a smoke line naming the pinned CPython version,
  and exits 0.
- `//third_party/cpython:stdlib_archive` — the generated
  `@cpython//:stdlib_archive` deterministic zip of the retained standard
  library. The in-repo `stdlib_archive` Starlark rule and the hermetic Go tool
  `//tools/stdlib_archive:stdlib_archive` pack the sources with sorted entry
  order, fixed DOS timestamp `1980-01-01 00:00:00`, mode `0644`, no extra
  fields, and deflate compression; no host `zip`, `tar`, `python`, or shell
  tool is invoked. `@cpython//:stdlib_archive_rebuild` is an identical
  generated target used only to prove deterministic rebuilds. The archive is
  consumed by `core/tools/python_eval`, which embeds its bytes at compile time
  and loads them from memory without external Python/stdlib files.
- `//third_party/cpython:stdlib_archive_test` — the hermetic archive verifier.
  It checks zip readability (including decompressing every entry), safe unique
  relative paths, sorted order, fixed timestamps, mode `0644`, no extra fields
  or encryption, deflate compression, content-policy compliance (including
  required and globally denied entries), and byte-for-byte equality with the
  rebuild target.
- `//third_party/cpython:cpython_runtime_tar` — the OCI runtime tar assembled
  from `interpreter_pkg` and `stdlib_pkg`. It packages the interpreter at
  `/usr/bin/python3.15` and the standard library under
  `/usr/lib/python3.15/...`, and is consumed by the OCI image and the image and
  mount tests.

The packaging targets `interpreter_pkg` and `stdlib_pkg` are the internal
building blocks for `cpython_runtime_tar`. The generated targets under
`@cpython//` (`interpreter`, `stdlib`, `runtime_files`, `python_headers`,
`libpython`, `stdlib_archive`) are implementation details; consumers use the
`//third_party/cpython:` aliases. `stdlib_archive_rebuild` is an internal
generated target paired with `stdlib_archive` for deterministic rebuild
verification.

With the `/usr/bin/python3.15` and `/usr/lib/python3.15/...` layout, no
`PYTHONHOME` is required.

All in-repo aliases are tagged `manual`, so wildcard builds such as
`bazel build //...` skip them.

## Platform support

Only linux/aarch64 is pinned. The retained aliases (including `:libpython`,
`:python_headers`, and `:stdlib_archive`) `select` on a linux/aarch64
`config_setting` and fall
through to `:unsupported_platform`, which fails at analysis time with a
descriptive message on any other host/target. The aliases are tagged `manual`
so wildcard builds skip them; explicit builds still resolve the select and
enforce the gate. Add a platform-specific pin and extend the select before
consuming this package on a new platform.

## Static libpython linking

The archive's `libpython` archive members are LLVM full-LTO bitcode (magic
`0x42 0x43 0xc0 0xde`), and the same is true for the extracted `build_libs/`
archives and HACL* objects. Direct linking works with the pinned hermetic
LLVM toolchain without re-pinning a non-LTO archive and without a bitcode
lowering action: the registered `//toolchains:aarch64_musl`
(`@llvm_toolchains//:linux_aarch64_to_linux_aarch64`) toolchain drives the
pinned `@llvm-toolchain-minimal-linux-arm64` `clang++`/`ld.lld` with
`-target aarch64-linux-musl --sysroot=/dev/null -static -fuse-ld=lld
-rtlib=compiler-rt -nostdlib++ --unwindlib=none`, musl `libc.a`, static
libc++/libc++abi/libunwind, and the toolchain's `-lpthread -ldl`. No extra
`linkopts` were required beyond the `cc_import` dependency closure; the
`cc_test` must set `linkstatic = True` so the `cc_toolchain` selects the
static musl runtime instead of dynamic `libc++.so`. The smoke test proves the
link and run using only declared Bazel inputs; `bazel aquery` shows no host
tool, shim, or network dependency in the compile/link actions.

The verification path is the targeted tests:

- `//third_party/cpython:libpython_smoke_test` — links and runs embedded
  libpython.
- `//third_party/cpython:stdlib_archive_test` — verifies the deterministic
  embedded stdlib archive.
- `//toolchains:python_version_test` — exercises the Bazel Python runtime.
- `//core:opencode_image_test` — verifies the image contains the CPython
  runtime at its packaged paths.
- `//core:opencode_mount_test` — verifies the mounted-image runtime.

Inspect the archive action with
`bazel aquery '@cpython//:stdlib_archive' --output=text`; it executes only the
hermetic Go packer binary over declared stdlib inputs with no host zip, tar,
python, shell, or network tool.

The image and mount tests run under the Bazel-provided `//tools/bwrap` wrapper
backed by the test-only pinned Debian bubblewrap in `third_party/bubblewrap`.
They require unprivileged user namespaces on a linux/aarch64 host and do not
use a host `bwrap` on `PATH`.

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
pruned and omitted from the generated globs. Keep the versioned
`config-<major>.<minor>-*` directory preserved by `_prune_stdlib` so the
real `libpython<major>.<minor>.a` remains reachable from
`lib/libpython<major>.<minor>.a`.
If the new archive's `python/build/lib` or `python/build/Modules/_hacl` set
changes, update the `build_libs` `cc_import` targets and dependency list in
`_render_build_file`; the chosen `_prune_stdlib` checks that the config
directory contains the archive before completing. The verifier requires the
`_render_build_file` template to remain statically evaluable, so those glob
and dependency literals cannot be derived from `_STDLIB_PACKAGES` or
`readdir()` at load time. New retained packages are picked up by the archive
from `:stdlib` automatically; update the exclusion policy in
`tools/stdlib_archive/main.go` and `requiredEntries` in the same file if the
runtime-required or globally denied set changes.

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
tar --zstd -xf <asset> && sha256sum python/install/bin/<interpreter>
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
`PYTHONDONTWRITEBYTECODE=1 <tree>/bin/<interpreter>`. Without it, importing the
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
interpreter and standard library. `LICENSE` is extracted verbatim from the
standard-library license file in the pinned archive. See `NOTICE` for
provenance and `THIRD_PARTY_NOTICES.md` for the license acknowledgements.

The upstream archive contains `pip`/`site-packages` and Tcl/Tk support files,
but this package prunes `site-packages`/`ensurepip` and does not package those
components or Tcl/Tk in the image; their license files do not ship here.

The `musl-lto+static-full` interpreter statically links musl libc and embeds
OpenSSL, zlib, expat, libmpdec, and libffi. The `libpython` link closure also
uses the archive's build-tree static archives for bzip2, lzma, zstd, sqlite3,
ncursesw/panelw, libedit, Berkeley DB, libuuid, Tcl/Tk,
Xft/Xrender/fontconfig/freetype, and X11/Xau/xcb; those come from the same
pinned upstream archive and are documented in
`THIRD_PARTY_NOTICES.md`. The fetched tree still contains
Tcl/Tk support files under `lib/` outside the versioned stdlib directory,
which are not packaged in the image. The upstream standard-library license
file contains no license text
for those components, so the archive does not carry their licenses. Their terms
remain upstream's and must be consulted from the respective projects or
python-build-standalone's release licensing information (or vendored separately
if redistribution compliance requires it).
