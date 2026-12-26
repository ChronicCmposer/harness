# busybox

This package source-vendors the BusyBox source tree at
[`git.busybox.net/busybox`](https://git.busybox.net/busybox), tracking the
1.38.0 release. It does not check in the source bytes; Bazel fetches the pinned
source tarball at build time from the URL and sha256 in `pin.json`, strips the
archive's top-level directory, installs the committed build configuration from
`overlay/`, renders the applet headers from `applets.bzl`, and generates the
external repo's `BUILD.bazel` from the module extension in
`busybox-module-extension.bzl`.

The pin stays **source-only** (`"source_only": true`, no `binary_sha256`,
no `binary`): the published artifact is compiled from the pinned source, not
downloaded. The generated external BUILD is a real `cc_binary` that builds a
**statically linked BusyBox executable**.

## Build recipe and `sh` exclusion

BusyBox's upstream build system is Kbuild/make. The configuration outputs a
direct C build needs are produced once by the upstream recipe and committed
under `overlay/`; the Bazel build never runs configure, make, or Kconfig. To
regenerate them, extract the pinned tarball in a scratch directory and run:

1. `make defconfig` — upstream default applet set.
2. Edit `.config` to remove the `sh` applet: turn off `CONFIG_SH_IS_ASH`,
   `CONFIG_SH_IS_HUSH`, `CONFIG_ASH`, and `CONFIG_HUSH`, then select
   `CONFIG_SH_IS_NONE=y`. Also set `CONFIG_STATIC=y` for a static link.
   Remove the BusyBox grep family as well: turn off `CONFIG_GREP`,
   `CONFIG_EGREP`, `CONFIG_FGREP`, and `CONFIG_FEATURE_GREP_CONTEXT` (and
   drop `findutils/grep.c` from the compiled sources and the grep usage macros
   from `usage.h`). The image ships GNU grep instead, so these applets must
   not exist in `busybox --list`.
3. `make oldconfig` to resolve the dependency graph.
4. `make V=1` to build and to capture the exact translation-unit set.

`CONFIG_TC` is disabled as well: BusyBox 1.38.0's tc applet references the
CBQ kernel uapi that modern headers no longer export, so the default applet
set does not compile without that exclusion. The resulting generated files are
committed at their upstream relative paths:

- `overlay/include/autoconf.h`
- `overlay/include/usage.h`
- `overlay/include/usage_compressed.h`
- `overlay/include/common_bufsiz.h`
- `overlay/include/embedded_scripts.h`
- `overlay/include/bbconfigopts.h`
- `overlay/include/bbconfigopts_bz2.h`

`overlay/include/applets.h`, `overlay/include/applet_tables.h`, and
`overlay/include/NUM_APPLETS.h` are **not** committed. They are rendered from
`applets.bzl` by the repository rule, and the extension explicitly skips those
three paths if an old copy is ever present, so generated output always wins.

## Applet data: `applets.bzl`

`third_party/busybox/applets.bzl` is the single source of truth for the applet
set: 401 enabled applets, sorted bytewise, with `sh` excluded. Each entry has
`name`, `kind` (`APPLET`, `APPLET_ODDNAME`, `APPLET_NOEXEC`, `APPLET_NOFORK`,
`APPLET_SCRIPTED`), `main`, `help`, `loc`, and `suid`. The same data drives:

- the generated BusyBox `applets.h`, `applet_tables.h`, and `NUM_APPLETS.h`;
- `//core`'s `/bin/<applet> -> /bin/busybox` rootfs symlinks.

The module extension passes `applets_json = json.encode(APPLETS)` as an explicit
repository-rule attribute. That is what invalidates `@busybox` when the applet
data changes; editing only the overlay would not be enough.

The Starlark render functions validate sortedness, uniqueness, reserved names,
allowed enum values, and C-identifier fields before emitting anything. For the
pinned configuration `render_applet_tables_h(APPLETS, features_from_autoconf(...))`
matches the old committed `applet_tables.h` byte-for-byte.

The applet set excludes `sh` (provided by bash) and `grep`, `egrep`, and
`fgrep` (provided by GNU grep 3.12; see `third_party/grep/`). `busybox --list`
therefore has 401 entries, and invoking `busybox grep` fails with
`grep: applet not found`.

The extension walks `//third_party/busybox:overlay` and installs each remaining
file into the external repo at its overlay-relative path. The generated
`cc_binary` compiles the pinned translation units selected by `make V=1` (plus
the `.c` files upstream `#include`s into them as textual headers) against those
installed headers. Because `sh` is not in the applet table, `./busybox --list` does not
contain `sh` and `./busybox sh -c ...` fails with `sh: applet not found`
(exit 127). Image assembly must therefore provide `/bin/sh` from bash (the image
rootfs contract points `/bin/sh` at `/bin/bash`).

## Supported entrypoints

- `//third_party/busybox:busybox` — an alias for the generated
  `@busybox//:busybox` executable: a static BusyBox built from the pinned
  source with no `sh` applet. Depend on the alias, not on `@busybox//` directly.
- `//third_party/busybox:configs` — an alias for the generated
  `@busybox//:configs` `filegroup` whose `srcs` are the shipped `configs/**`
  defconfig examples (for example `configs/android_defconfig`). This is a
  reference configuration surface, not the configuration used to build the
  binary. Depend on the alias, not on `@busybox//` directly.
- `//third_party/busybox:overlay` — the committed configure/make outputs
  installed into the external repo by the module extension. This is an
  implementation detail of the extension, not a public dependency.

## Platform support

The source archive is platform-independent. The generated executable is
Linux-only in practice and is built with the repo's hermetic zero-sysroot LLVM
static-musl aarch64 toolchain; `CONFIG_STATIC=y` and `linkstatic`/`-static`
produce a statically linked ELF. There is no per-platform pin and no
`busybox-platform.bzl`.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`,
`source_only`, and `strip_prefix` together. `version` is the BusyBox release;
`upstream` is the `busybox.net` source tarball URL; `asset` must be the basename
of `upstream`; and `strip_prefix` is the archive's top-level directory
(`busybox-<version>`). Verify the archive hash before committing:

```sh
curl -fsSL <upstream> | sha256sum
```

That value must equal `sha256`; `sha256` is the archive (tarball) hash. This is
a source-only dependency, so set `"source_only": true` and **omit**
`binary_sha256` (there is no downloaded binary to hash). Do not set `binary`
either: the verifier rejects a `source_only` pin that also carries `binary`.
After changing the version, regenerate `overlay/include/autoconf.h`,
`usage.h`, `usage_compressed.h`, and the other committed generation outputs with
the recipe above. Then re-derive `APPLETS` from the newly generated
`applets.h`, `applet_tables.h`, and `autoconf.h` (parse only the enabled
`APPLET*` lines, resolve `IF_*`/`IF_NOT_*` against `autoconf.h`, and cross-check
`main`/`loc`/`suid` against the arrays). Commit only `applets.bzl` plus the
remaining overlay headers: do not re-add the three generated headers. Finally
run:

```sh
bazel test //third_party/... //core:rootfs_applets_test
bazel build //third_party/busybox:busybox //core:rootfs_base
```

That confirms the new hash, configuration, applet table, and rootfs symlinks
are consistent.

## Reproducibility

The pinned `sha256` turns any upstream change into a loud fetch failure rather
than silent corruption. The committed overlay freezes the exact configuration
and generated headers, so the build does not depend on the host's Kconfig or
toolchain probing. If long-term reproducibility is required, vendor the archive
or mirror it in controlled storage and update `upstream`/`sha256` together.

## License and provenance

BusyBox is licensed under the GNU General Public License, version 2 only
(GPL-2.0-only). `LICENSE` is copied verbatim from the root of the upstream
source archive. The bundled bzip2 applet is separately licensed under a
BSD-style license; see `THIRD_PARTY_NOTICES.md` for that acknowledgement and
`NOTICE` for BusyBox provenance.
