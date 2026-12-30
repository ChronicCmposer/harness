# file / libmagic

Source-vendored [file(1)](https://www.astron.com/charles_software/)
(BSD-style), built as a static `file` binary plus static libmagic from the
pinned source in `pin.json`.

The pinned tarball ships the `magic/Magdir/**` source rules but not a compiled
`magic.mgc`. The repository rule installs two committed configure/make outputs:

| overlay path | origin |
| --- | --- |
| `config.h` | `./configure --disable-shared --enable-static --disable-{zlib,bzlib,xzlib,zstdlib,lzlib,libseccomp}` |
| `src/magic.h` | `sed` substitution of `src/magic.h.in` (Makefile rule) |
| `src/magic_path.h` | hand-written; defines the compiled-in `MAGIC` path |

`config.h` was produced once outside the repo by upstream `configure` with
every optional compression backend and libseccomp disabled; its `HAVE_*`
feature macros were checked against the hermetic linux/aarch64 musl headers so
the binary needs no shared libraries. The BUILD force-includes the committed
`src/magic_path.h`, which defines `MAGIC` as `/usr/share/misc/magic.mgc`.

A genrule runs the just-built static `file` over the pinned `magic/Magdir`
sources to produce `magic.mgc` at build time (the toolchain and host are both
linux/aarch64). `core/BUILD.bazel` installs it at `/usr/share/misc/magic.mgc`,
the path compiled into the binary.
