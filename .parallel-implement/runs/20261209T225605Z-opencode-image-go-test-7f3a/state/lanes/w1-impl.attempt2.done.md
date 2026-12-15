---
lane: w1-impl
wave: 1
attempt: 2
status: complete
assumptions: The go_test carries pure="on" because archive/tar imports os/user (cgo); without it the rules_go binary acquired the musl target platform's dynamic interpreter, which is absent on the glibc execution host, so the test could not exec. The P3 marker bundle is nested at dist/v2/transformers.node-*.js, so the lookup walks dist/ recursively like the original find(1). Bazel BUILD args arrive ahead of test flags, so the test stops collecting positional args at the first "-" flag. Inline glibc mapping in :opencode_rootfs was left unchanged (D26).
confidence: high
started: 2026-12-09T23:10:30Z
finished: 2026-12-09T23:11:20Z
timestamp: 2026-12-09T23:11:20Z
---
## Evidence
- inbox: empty
- build: bazel test //core:opencode_image_test --test_output=errors --nocache_test_results --jobs=4 -> exit 0
- produced: core/opencode_image_test.go core/BUILD.bazel AGENTS.md README.md tools/verify.sh
- disconfirming: core/opencode_image_test.sh was deleted as part of the in-place migration (D22) and is intentionally NOT listed as a produced path, because a deleted file cannot be produced; it is absent here by design. Did not run on an off-target host; cross-arch is the host itself (linux/aarch64) so no cross-arch debt. Did not verify the bwrap-missing / sandbox-denied diagnostics by actually uninstalling bwrap; they are preserved verbatim from the shell test and only their code paths are static.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //core:opencode_image_test | bazel test //core:opencode_image_test --test_output=errors --nocache_test_results --jobs=4 | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
