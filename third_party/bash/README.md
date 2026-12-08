# GNU Bash 5.3

Pinned source archive for GNU Bash 5.3 with the twenty upstream patches
`bash53-001` through `bash53-020` applied in order.

`pin.json` is the source of truth. `bash-module-extension.bzl` downloads the
base tarball, applies every patch with `patch -p0`, installs the committed
configure/make outputs from `//third_party/bash:overlay`, and generates the
external repo's `BUILD.bazel`.

Bash is configure-driven, so the extension does not compile the raw tarball.
Instead, the configure/make outputs the C build needs are committed under
`overlay/` and installed at the same relative paths in the external repo:

| overlay path | source | role |
|---|---|---|
| `config.h`, `config-top.h`, `config-bot.h` | `./configure` | feature and portability macros |
| `buildconf.h` | `./configure` | build-environment macros |
| `pathnames.h` | `./configure` | configured install pathnames |
| `version.h` | `make version.h` | `DISTVERSION`/`BUILDVERSION`/`SCCSVERSION` |
| `signames.h`, `lsignames.h` | `make signames.h` | signal-name translation table |
| `syntax.c` | `mksyntax` | generated syntax table |
| `y.tab.c`, `y.tab.h` | shipped/patched parser | shell grammar parser |
| `builtins/builtins.c` | `mkbuiltins` | builtin dispatch table |
| `builtins/builtext.h` | `mkbuiltins` | builtin help index |
| `builtins/pipesize.h` | `make pipesize.h` | pipe buffer size |
| `builtins/<name>.c` | `mkbuiltins` from `<name>.def` | per-builtin implementation |

The extension renders `cc_binary(name = "bash", ...)` with the pinned sources
plus these generated sources, links the bundled readline/sh/glob/tilde/termcap
libraries with the repository's hermetic static-musl LLVM toolchain, and sets
`linkstatic = True` plus `-static`. There is no generated build rule, no `configure`, and
no `make` at build time.

Two generated macros are adjusted for the static-musl target:
`USING_BASH_MALLOC` is undefined because the musl static runtime does not
provide a working `sbrk`, and `HAVE_ARC4RANDOM` is undefined because musl does
not declare `arc4random`. Bash then uses libc `malloc`, which is the normal
`--without-bash-malloc` configuration.

`rules_cc`'s `cc_binary` has no `hdrs` attribute, so the generated headers are
declared by a `cc_library(name = "bash_headers", hdrs = glob([...]))` that the
`cc_binary` depends on.
