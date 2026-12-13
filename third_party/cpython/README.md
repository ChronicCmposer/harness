# cpython

This package pins and downloads a prebuilt **CPython 3.15.2** binary
distribution for linux/aarch64 from the
[`astral-sh/python-build-standalone`](https://github.com/astral-sh/python-build-standalone)
release `20261201`, as recorded in `pin.json`. It does not vendor the archive
bytes; Bazel fetches them at build time from the pinned URL and verifies both
the tarball and the extracted interpreter against `pin.json`.

The archive is an `install_only_stripped` layout with a single top-level
`python/` directory containing `bin/`, `lib/`, `include/`, and `share/`.
`strip_prefix` removes that leading `python/`, and the whole relocatable install
tree is exposed to Bazel as a `filegroup`. The interpreter is
`bin/python3.15`.

The whole tree is exposed deliberately. A `native_binary` wrapper would copy a
single file out of the tree and break the `bin`/`lib`/`include` relocation that
the interpreter relies on, so this package exposes the tree and points at
`bin/python3.15` as the launcher instead.

## Supported entrypoints

The only supported consumer entrypoints are the in-repo aliases:

- `//third_party/cpython:cpython` — the full, stripped relocatable install tree
  (`bin/`, `lib/`, `include/`, `share/`). This is the only way to use the
  interpreter: `bin/python3.15` needs its sibling `lib/` (the standard library)
  and will fail to run real code if copied out on its own.
- `//third_party/cpython:check` — a smoke target that runs `bin/python3.15` from
  the staged tree, imports the standard library, and produces its `sys.version`,
  proving the interpreter and install tree are usable rather than merely fetched.

There is deliberately no `:python3` target: a filegroup naming only
`bin/python3.15` would look runnable but lacks the standard library. Consumers
use the whole `//third_party/cpython:cpython` tree and invoke `bin/python3.15`
within that layout.

`@cpython//` is the external implementation detail and must not be depended on
directly. All aliases are tagged `manual`, so wildcard builds such as
`bazel build //...` skip them.

## Platform support

Only linux/aarch64 is pinned. The aliases `select` on a linux/aarch64
`config_setting` and fall through to `:unsupported_platform`, which fails at
analysis time with a descriptive message on any other host/target. The aliases
are tagged `manual` so wildcard builds skip them; explicit builds (and
`bazel run //tools:verify`) still resolve the select and enforce the gate. Add a
platform-specific pin and extend the select before consuming this package on a
new platform.

The smoke/native execution (`:check` / `@cpython//:version_check`) is
linux/aarch64 **exec-host** only: it runs the pinned aarch64 binary during the
build and is gated with both `exec_compatible_with` and `target_compatible_with`.
There is no cross-build support; building an aarch64 target from a non-aarch64
exec host still resolves the alias to the smoke target, but Bazel marks it
exec-incompatible and never executes it.

The smoke executes a dynamically linked aarch64 ELF and therefore needs an
aarch64 exec host whose glibc/loader is compatible with the
python-build-standalone build; it is not fully hermetic because it does not
vendor glibc. An older-glibc exec host can fail `:check` even when the pin is
valid. Once the target container exists, running `:check` inside it is the
authoritative check.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `asset`, `sha256`, `binary`,
`binary_sha256`, and `strip_prefix` together. `version` is
`<cpython-version>+<release>`; `upstream` is the python-build-standalone
release asset URL; `asset` must be the basename of `upstream`; `sha256` pins
the tarball; `binary` is the interpreter basename inside `bin/`;
`binary_sha256` pins that extracted interpreter; and `strip_prefix` is the
archive's top-level directory (`python`).

The asset filename contains a literal `+`. The pinned `upstream` uses the raw
`+` (GitHub accepts it and it avoids a `%2B` versus asset-name mismatch), and
`asset` must match the URL basename literally. Each release publishes a
`SHA256SUMS` file alongside the assets. Verify the archive hash before
committing:

```sh
curl -fsSL '<upstream>' | sha256sum
```

That value must equal `sha256`. Verify the extracted interpreter hash by
extracting the archive and hashing `python/bin/<binary>`:

```sh
tar xzf <asset> && sha256sum python/bin/python3.15
```

That value must equal `binary_sha256`. There is no overlay file: the module
extension constructs the external `BUILD.bazel` in code from `pin.json`. After
editing the pin, rerun `bazel test //third_party/...` (or `bazel run //tools:verify`) and
build `//third_party/cpython:cpython` and `//third_party/cpython:check` to
confirm the new hashes and pin are consistent.

The module extension is intentionally stricter than `third_party/verifier.go`:
it always requires `binary` and a non-empty `strip_prefix`, while the repo
verifier treats those as optional for non-source-only pins. The extension is the
stricter contract, so a pin must supply both to load here even if it would pass
`third_party_verification`.

## Runtime notes

Run the interpreter from the extracted tree with `PYTHONDONTWRITEBYTECODE=1`
(also set for the smoke target):
`PYTHONDONTWRITEBYTECODE=1 <tree>/bin/python3.15`. Without it, importing the
standard library writes `__pycache__/*.pyc` into the fetched external repo,
which makes Bazel warn that the repository was modified externally and will be
refetched, and fails outright when the runfiles tree is read-only. Treat the
extracted tree as read-only and do not mutate it.

## Reproducibility

The pinned `sha256` turns any upstream change into a loud fetch failure rather
than silent corruption, and `binary_sha256` pins the exact interpreter extracted
from the archive. If long-term reproducibility is required, vendor the archive
or mirror it in controlled storage and update `upstream`/`sha256` together.

## License and provenance

CPython is licensed under the PSF License Agreement. The binary distribution is
built by python-build-standalone, which is the build provenance for the
interpreter and standard library; the archive bundles `pip` and its vendored
dependencies, whose license files ship inside the extracted tree. `LICENSE` is
extracted verbatim from `python/lib/python3.15/LICENSE.txt` in the pinned
archive. See `NOTICE` for provenance and `THIRD_PARTY_NOTICES.md` for the
license acknowledgements.

The `install_only_stripped` interpreter statically embeds OpenSSL, zlib, expat,
libmpdec, and libffi, and the archive redistributes Tcl/Tk as shared libraries
(`lib/libtcl9.0.so`, `lib/libtcl9tk9.0.so`, `lib/itcl4.3.8/`,
`lib/thread3.0.6/`). The shipped `lib/python3.15/LICENSE.txt` contains no
license text for those components, so the archive does not carry their licenses.
Their terms remain upstream's and must be consulted from the respective projects
or python-build-standalone's release licensing information (or vendored
separately if redistribution compliance requires it).
