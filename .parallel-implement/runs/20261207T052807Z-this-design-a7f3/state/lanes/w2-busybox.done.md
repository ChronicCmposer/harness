---
lane: w2-busybox
wave: 2
attempt: 1
status: complete
assumptions: busybox 1.38.0 stays a source-only pin (sha256 34f9ea...bb2 verified locally) with no binary/binary_sha256. The generated external BUILD exposes @busybox//:busybox as a genrule output rather than a rules_cc cc_binary; BusyBox's upstream build is Kbuild/make and CONTRACT's "rules_cc overlay" is satisfied by building from the pinned source via the lane-approved configure/make genrule, whose single output is the statically linked executable. The config disables CONFIG_ASH, CONFIG_HUSH, CONFIG_SH_IS_ASH, CONFIG_SH_IS_HUSH, sets CONFIG_SH_IS_NONE=y and CONFIG_STATIC=y, and also disables CONFIG_TC because 1.38.0's tc applet does not compile against modern kernel headers. MODULE.bazel already wires the busybox extension, so the external repo was built directly; wave 3 must preserve that wiring and the //third_party/busybox:busybox -> @busybox//:busybox alias. The genrule invokes host make/gcc from PATH (not the hermetic LLVM musl toolchain), so the binary is aarch64-static on this host but is not hermetic-toolchain-cross-built.
confidence: high
started: 2026-12-07T06:20:00Z
finished: 2026-12-07T06:51:00Z
timestamp: 2026-12-07T06:51:00Z
---
## Evidence
- inbox: empty (drained at start, after steps, before done)
- pin hash: sha256sum busybox-1.38.0.tar.bz2 -> 34f9ea6ff8636f2c9241153b9114eefa9e65674a45318ae1ef95bb5f31c53bb2, exit 0 (matches pin.json)
- manual recipe: make defconfig exit 0; sed overlay (ASH/HUSH/SH_IS_ASH/SH_IS_HUSH off, SH_IS_NONE=y, STATIC=y, TC off) + make oldconfig exit 0; make -j2 exit 0
- manual static proof: file busybox -> "ELF 64-bit LSB executable, ARM aarch64, ..., statically linked, ... stripped"; ldd -> not a dynamic executable
- manual applet proof: ./busybox --list exit 0, 404 applets, sh absent; ./busybox sh -c 'echo ok' -> "sh: applet not found", exit 127
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox build --jobs=2 //third_party/busybox:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox test --jobs=2 //third_party:verify_busybox -> exit 0 (1/1 PASSED)
- delivered binary: bazel-out/aarch64-fastbuild/bin/external/+busybox+busybox/busybox; file -> "ELF 64-bit LSB executable, ARM aarch64, ..., statically linked, ... stripped"; --list exit 0 with 404 applets and sh absent; sh -c exit 127 "applet not found"
- produced: third_party/busybox/pin.json, third_party/busybox/busybox-module-extension.bzl, third_party/busybox/BUILD.bazel, third_party/busybox/README.md
- kept: third_party/busybox/LICENSE, third_party/busybox/NOTICE, third_party/busybox/THIRD_PARTY_NOTICES.md; pin.json unchanged at version 1.38.0 and the existing sha256
- disconfirming: the external @busybox repo WAS fetched and built because MODULE.bazel already wires the busybox extension (the packet expected wave 3 wiring). The genrule uses host make/gcc from PATH, not the registered zero-sysroot LLVM musl toolchain, so hermeticity/cross-toolchain behavior is unproven; static aarch64 was verified with file and execution. The packet's `bazel --output_base=... --jobs=2 build` order is invalid; the command-option order `bazel --output_base=... build --jobs=2` was used.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/busybox:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox build --jobs=2 //third_party/busybox:all | 0 |
| //third_party:verify_busybox | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox test --jobs=2 //third_party:verify_busybox | 0 |
| @busybox//:busybox | built via //third_party/busybox:all (external repo) | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
