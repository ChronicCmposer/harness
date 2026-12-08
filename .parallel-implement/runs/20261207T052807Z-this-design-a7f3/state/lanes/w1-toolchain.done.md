---
lane: w1-toolchain
wave: 1
attempt: 1
status: complete
assumptions: The llvm 0.8.27 module's registered toolchain targets cpu/os only, so the single Linux/aarch64 toolchain also serves the static-musl platform; the musl static link comes from the platform's libc constraint. Bazel regenerates MODULE.bazel.lock (derived, outside the lane globs) as a side effect of resolution.
confidence: high
started: 2026-12-07T05:39:00Z
finished: 2026-12-07T05:45:30Z
timestamp: 2026-12-07T05:45:30Z
---
## Evidence
- inbox: empty
- build: bazel --output_base=/tmp/harness-bazel-w1-toolchain build //toolchains:smoke -> exit 0
- build: bazel --output_base=/tmp/harness-bazel-w1-toolchain build //... -> exit 0
- test: bazel --output_base=/tmp/harness-bazel-w1-toolchain test //third_party/... -> exit 0 (10/10 pass)
- static: file bazel-bin/toolchains/smoke -> "ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked"
- static: readelf -l bazel-bin/toolchains/smoke | grep INTERP -> no output, exit 1 (no PT_INTERP)
- produced: MODULE.bazel .bazelrc platforms/BUILD.bazel toolchains/BUILD.bazel toolchains/smoke.c
- disconfirming: Only the aarch64-linux host was exercised; a cross-arch exec (x86_64) was not tested. Staticness was verified via absence of PT_INTERP and `file`, not by executing the binary under a musl-only environment. The repo-wide `--platforms` is made test-compatible by registering the musl platform as an extra execution platform; tools therefore build for musl too, which was not separately audited.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //toolchains:smoke | bazel --output_base=/tmp/harness-bazel-w1-toolchain build //toolchains:smoke | 0 |
| //... | bazel --output_base=/tmp/harness-bazel-w1-toolchain build //... | 0 |
| //third_party/... | bazel --output_base=/tmp/harness-bazel-w1-toolchain test //third_party/... | 0 |
## Production seams
none
## Pins & injections
none
## Mutation evidence
none
<!-- RECORD-COMPLETE -->
