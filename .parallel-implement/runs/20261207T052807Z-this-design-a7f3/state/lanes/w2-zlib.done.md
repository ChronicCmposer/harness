---
lane: w2-zlib
wave: 2
attempt: 1
status: complete
assumptions: zlib 1.3.1 is source-only (upstream https://zlib.net/fossils/zlib-1.3.1.tar.gz, sha256 9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23, strip_prefix zlib-1.3.1); the generated external BUILD compiles the pinned top-level C sources directly into a static cc_library named zlib (no prebuilt .a); gzguts.h defines _POSIX_SOURCE after stdio.h, so the library sets local_defines _DEFAULT_SOURCE=1 and _LARGEFILE64_SOURCE=1 (mirroring zlib's own configure) to expose lseek under the hermetic strict-C toolchain; MODULE.bazel wiring and the in-repo alias are wave 3 scope.
confidence: high
started: 2026-12-07T06:41:00Z
finished: 2026-12-07T06:47:00Z
timestamp: 2026-12-07T06:47:00Z
---
## Evidence
- produced: third_party/zlib/pin.json, third_party/zlib/zlib-module-extension.bzl, third_party/zlib/BUILD.bazel
- inbox: empty (checked at start and before completion)
- pin hash: `sha256sum zlib-1.3.1.tar.gz` = 9a93b2b7dfdac77ceba5a558a580e74667dd6fede4585b91eefb60f03b72df23 (exit 0, matches pin.json)
- build: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-zlib build --jobs=2 //third_party/zlib:all` -> exit 0 (0 rules; package exports pin.json + extension only, matching the no-alias contract)
- test: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-zlib test --jobs=2 //third_party:verify_zlib` -> PASSED, exit 0
- external static build (scratch copy only, MODULE wired in the copy): `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-zlib-scratch build --jobs=2 @zlib//:zlib //:smoke` -> exit 0; `file bazel-out/.../external/harness++zlib+zlib/libzlib.a` = "current ar archive", members adler32.pic.o compress.pic.o crc32.pic.o deflate.pic.o gzclose.pic.o gzlib.pic.o gzread.pic.o gzwrite.pic.o infback.pic.o inffast.pic.o ...
- link proof (scratch copy only): //:smoke with `deps=["@zlib//:zlib"]` -> exit 0; `file libsmoke.ifso` = "ELF 64-bit LSB pie executable, ARM aarch64" (built with the repo's hermetic aarch64 platform)
- disconfirming: the delivered workspace does not wire `@zlib` (MODULE.bazel is wave 3 scope), so `@zlib//:zlib` cannot be built from the delivered tree until wave 3; the external library build was proven only in an out-of-tree scratch module. `//third_party/zlib:all` selects 0 rules because the in-repo package has no alias. Not exercised: macOS, Windows, non-aarch64, or shared-library builds; only the static aarch64 target was linked.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/zlib:all | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-zlib build --jobs=2 //third_party/zlib:all` | 0 |
| //third_party:verify_zlib | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-zlib test --jobs=2 //third_party:verify_zlib` | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
