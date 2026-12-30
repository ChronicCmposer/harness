# jq

Source-vendored [jq](https://jqlang.github.io/jq/) (MIT), built from the
pinned source in `pin.json` as a fully static `jq` binary with its bundled oniguruma regular-expression engine.

The pinned release tarball ships `configure`, the generated `src/parser.c` and
`src/lexer.c`, and the bundled `vendor/oniguruma` and `vendor/decNumber` sources.
The repository rule downloads it and installs the committed `overlay/` files that upstream's
`make`/`configure` would otherwise generate:

| overlay path | origin |
| --- | --- |
| `src/builtin.inc` | `od`/`sed` expansion of `src/builtin.jq` (Makefile rule) |
| `src/config_opts.inc` | the `./config.status --config` string |
| `vendor/oniguruma/src/config.h` | oniguruma's `configure` output |

jq has no `configure`-generated `config.h`; upstream passes its feature macros
on the compiler command line via `DEFS`. The generated BUILD supplies the
musl-compatible subset of those macros as `copts`. Legacy libm symbols musl
does not provide (`drem`, `exp10`, `gamma`, `pow10`, `scalb`, `significand`)
are intentionally not defined, so jq's `LIBM_DD_NO` fallbacks apply; jq's
regex functions are fully enabled through the bundled oniguruma.
