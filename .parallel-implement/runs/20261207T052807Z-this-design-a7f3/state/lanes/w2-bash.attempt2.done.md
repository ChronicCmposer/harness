---
lane: w2-bash
wave: 2
attempt: 2
status: complete
assumptions: The twenty bash53 patches apply in lexical 001..020 order with -p0 to a fresh bash-5.3 tree (verified on the host); the generated-BUILD genrule is the correct build vehicle because bash is configure-driven; the external repo is not fetched until wave 3 wires MODULE.bazel.
confidence: high
started: 2026-12-07T06:42:05Z
finished: 2026-12-07T06:42:45Z
timestamp: 2026-12-07T06:42:45Z
---
## Evidence
- inbox: empty
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash build --jobs=2 //third_party/bash:all -> exit 0 (package contains only exports_files, so the command selects 0 buildable rules; exports are exercised by the verifier test)
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash test --jobs=2 //third_party:verify_bash -> PASSED, exit 0
- pin hash check: base `sha256sum bash-5.3.tar.gz` = 0d5cd86965f869a26cf64f4b71be7b96f90a3ba8b3d74e27e8e9d9d5550f31ba (exit 0); all twenty `bash53-001..020` hashes matched the supplied values.
- patch application: extracted base then `patch -p0 -i bash53-NNN` for 001..020 -> exit 0 each; `patchlevel.h` afterwards `#define PATCHLEVEL 20`.
- static-build recipe: manual replication with the repo hermetic clang (`CC=.../bin/clang AR=.../bin/llvm-ar RANLIB=.../bin/llvm-ranlib ./configure --prefix=/usr --enable-static-link --disable-nls && make -j4`) -> exit 0; `file bash` = "ELF 64-bit LSB executable, ARM aarch64, statically linked"; `./bash --version` = "GNU bash, version 5.3.20(1)-release".
- produced: third_party/bash/pin.json, third_party/bash/bash-module-extension.bzl, third_party/bash/BUILD.bazel, third_party/bash/README.md
- disconfirming: The external repo @bash was NOT fetched or built (MODULE.bazel is wave 3 scope), so @bash//:bash was not exercised in this lane. //third_party/bash:all selected 0 rules by design (exports_files only); the verifier test, not that build, validates the package. The static-bash recipe was proven by manual replication outside Bazel, not by building the generated external BUILD; wave 3 must confirm the genrule inside the sandbox. Not checked: macOS/Windows, and a second toolchain.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/bash:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash build --jobs=2 //third_party/bash:all | 0 |
| //third_party:verify_bash | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash test --jobs=2 //third_party:verify_bash | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
