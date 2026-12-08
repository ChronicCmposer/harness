---
lane: w1-toolchain
wave: 1
attempt: 2
status: complete
assumptions: Operator decision A — only the concrete `@llvm_toolchains//:linux_aarch64_to_linux_aarch64` toolchain is registered, with no `exec`/`target` tag calls; the llvm 0.8.27 extension defaults to all supported exec/target platforms and still generates the concrete repo. `use_repo` is retained because Bazel requires it for the extension repo. The single Linux/aarch64 toolchain serves the static-musl platform because the module's registered toolchains target cpu/os only. `MODULE.bazel.lock` is Bazel-regenerated (derived, outside the lane globs) as a side effect of resolution.
confidence: high
started: 2026-12-07T05:51:00Z
finished: 2026-12-07T05:55:30Z
timestamp: 2026-12-07T05:55:30Z
---
## Evidence
- inbox: empty
- build: bazel --output_base=/tmp/harness-bazel-w1-toolchain2 build //toolchains:smoke -> exit 0
- build: bazel --output_base=/tmp/harness-bazel-w1-toolchain2 build //... -> exit 0
- test: bazel --output_base=/tmp/harness-bazel-w1-toolchain2 test //third_party/... -> exit 0 (10/10 pass)
- static: file bazel-bin/toolchains/smoke -> "ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked" (exit 0)
- static: readelf -l bazel-bin/toolchains/smoke | grep INTERP -> no output, exit 1 (no PT_INTERP)
- alias: bazel query 'deps(//platforms:linux_aarch64_musl, 1)' -> @llvm//platforms:linux_aarch64_musl (exit 0)
- alias: bazel query 'deps(//toolchains:aarch64_musl, 1)' -> @llvm_toolchains//:linux_aarch64_to_linux_aarch64 (exit 0)
- produced: MODULE.bazel .bazelrc platforms/BUILD.bazel toolchains/BUILD.bazel toolchains/smoke.c
- disconfirming: Only the aarch64-linux host was exercised; a cross-arch exec (x86_64) was not tested. Staticness was verified via `file` and absence of PT_INTERP, not by executing the binary under a musl-only environment. The repo-wide `--platforms` is made test-compatible by registering the musl platform as an extra execution platform. No tag calls means the extension generates all supported platform pairs; only the one concrete aarch64 toolchain is registered, but the extra generated toolchains are not separately audited.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //toolchains:smoke | bazel --output_base=/tmp/harness-bazel-w1-toolchain2 build //toolchains:smoke | 0 |
| //... | bazel --output_base=/tmp/harness-bazel-w1-toolchain2 build //... | 0 |
| //third_party/... | bazel --output_base=/tmp/harness-bazel-w1-toolchain2 test //third_party/... | 0 |
## Production seams
none
## Pins & injections
none
## Mutation evidence
none
<!-- RECORD-COMPLETE -->
