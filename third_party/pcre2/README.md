# PCRE2

Source-vendored PCRE2 (BSD-3-Clause) from the pinned source in `pin.json`,
built as a static 8-bit library
(`libpcre2-8.a`) with Unicode support and the SLJIT JIT enabled.

The repository rule downloads the pinned GitHub release tarball and installs
the configure-generated files under `overlay/`:

| overlay path | origin |
| --- | --- |
| `src/config.h` | `./configure --disable-shared --enable-static --enable-jit --disable-pcre2-16 --disable-pcre2-32 --disable-pcre2grep-jit` |
| `src/pcre2.h` | configure substitution of `src/pcre2.h.in` |
| `src/pcre2_chartables.c` | copy of the shipped `src/pcre2_chartables.c.dist` |

Only the 8-bit library is built: GNU grep uses `PCRE2_CODE_UNIT_WIDTH 8` and
the 8-bit library already handles UTF-8 patterns. The 16-bit and 32-bit
libraries are disabled. NLS is not used.
