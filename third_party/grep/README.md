# GNU grep 3.12

Source-vendored GNU grep 3.12 (GPL-3.0-or-later), built as a static `grep`
binary with PCRE2 10.50 (`-P`) support and NLS disabled.

The repository rule downloads the pinned GNU release tarball, installs the
configure/make-generated files under `overlay/` (config.h, gnulib headers,
colorize wrapper, and upstream `egrep`/`fgrep` scripts), and generates the
external repo's BUILD.bazel. The generated `grep` target builds the pinned
gnulib replacement library and links it against `@pcre2//:pcre2`.

`egrep` and `fgrep` are the upstream generated scripts shipped unchanged:
they print an obsolescence warning on stderr and exec `grep -E` / `grep -F`.
