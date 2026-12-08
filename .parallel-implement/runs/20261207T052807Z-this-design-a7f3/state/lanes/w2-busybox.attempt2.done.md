---
lane: w2-busybox
wave: 2
attempt: 2
status: complete
assumptions: busybox 1.38.0 stays a source-only pin (sha256 34f9ea6ff8636f2c9241153b9114eefa9e65674a45318ae1ef95bb5f31c53bb2 verified locally). The generated @busybox//:busybox is now a real cc_binary over the pinned sources, not a genrule: the extension installs the committed configure/make outputs under //third_party/busybox:overlay at their upstream relative paths and renders a cc_binary whose srcs are the exact 582 translation units `make V=1` compiled for the defconfig with CONFIG_ASH/CONFIG_HUSH/CONFIG_SH_IS_ASH/CONFIG_SH_IS_HUSH off, CONFIG_SH_IS_NONE=y, CONFIG_STATIC=y, and CONFIG_TC off. The 28 .c files that upstream #includes into those units are declared as textual headers so Bazel stages them. No configure, make, Kconfig, or genrule runs at build time. MODULE.bazel already wires the busybox extension, so @busybox was built directly; the //third_party/busybox:busybox alias still points at @busybox//:busybox.
confidence: high
started: 2026-12-07T07:15:00Z
finished: 2026-12-07T07:28:45Z
timestamp: 2026-12-07T07:28:45Z
---
## Evidence
- inbox: empty (drained at start, after implementation, and before done)
- pin hash: sha256sum /tmp/busybox-1.38.0.tar.bz2 -> 34f9ea6ff8636f2c9241153b9114eefa9e65674a45318ae1ef95bb5f31c53bb2, exit 0 (matches pin.json)
- recipe capture: make defconfig exit 0; shell/static/TC sed overlay; yes '' | make oldconfig exit 0; make -j2 V=1 exit 0
- generated capture: built tree diffed against a pristine extraction; committed autoconf.h, applets.h, usage.h, usage_compressed.h, applet_tables.h, NUM_APPLETS.h, common_bufsiz.h, embedded_scripts.h, bbconfigopts.h, bbconfigopts_bz2.h under overlay/include/; include/config/*.h intentionally omitted (split-include dependency-tracking only, no source includes it)
- source set: parsed make V=1 for 582 `-c -o` translation units; scanned #include "*.c" and staged the 28 included .c files as textual headers
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox build --jobs=2 @busybox//:busybox -> exit 0
- build-all: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox build --jobs=2 //third_party/busybox:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox test --jobs=2 //third_party:verify_busybox -> exit 0 (1/1 PASSED)
- grep: grep -rn genrule third_party/busybox -> no output, exit 1
- static proof: delivered bazel-bin/external/+busybox+busybox/busybox -> ELF 64-bit LSB executable, ARM aarch64, statically linked; ldd -> not a dynamic executable
- applet proof: ./busybox --list -> exit 0, 404 applets, sh absent; ./busybox sh -c 'echo ok' -> exit 127, "sh: applet not found"
- disconfirming: the committed autoconf.h carries the scratch build timestamp (AUTOCONF_TIMESTAMP), so regenerating the overlay changes that header byte-for-byte; the delivered binary is not stripped (static and functional but larger than the attempt-1 make output); include/config/*.h is absent by design because it is unused by a direct C build. The toolchain is the repo's hermetic static-musl LLVM aarch64 target, unlike attempt 1's host gcc/make genrule.
- produced: third_party/busybox/pin.json third_party/busybox/busybox-module-extension.bzl third_party/busybox/BUILD.bazel third_party/busybox/README.md third_party/busybox/overlay/include/autoconf.h third_party/busybox/overlay/include/applets.h third_party/busybox/overlay/include/usage.h third_party/busybox/overlay/include/usage_compressed.h third_party/busybox/overlay/include/applet_tables.h third_party/busybox/overlay/include/NUM_APPLETS.h third_party/busybox/overlay/include/common_bufsiz.h third_party/busybox/overlay/include/embedded_scripts.h third_party/busybox/overlay/include/bbconfigopts.h third_party/busybox/overlay/include/bbconfigopts_bz2.h
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| @busybox//:busybox | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox build --jobs=2 @busybox//:busybox | 0 |
| //third_party/busybox:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox build --jobs=2 //third_party/busybox:all | 0 |
| //third_party:verify_busybox | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-busybox test --jobs=2 //third_party:verify_busybox | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
