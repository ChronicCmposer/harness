---
lane: w2-expat
wave: 2
attempt: 1
status: complete
assumptions: Expat 2.7.1 is a source-only pin (sha256 verified locally against GitHub). The generated external BUILD compiles lib/xmlparse.c, lib/xmlrole.c, and lib/xmltok.c into a static cc_library named expat; xmltok_impl.c and xmltok_ns.c are textual_hdrs because xmltok.c includes them. The extension installs a checked-in lib/expat_config.h (BYTEORDER/HAVE_*/XML_* macros) so the sources' quoted include resolves from the source directory, and passes XML_STATIC through local_defines so it reaches dependents. The delivered workspace MODULE.bazel is not edited (wave 3 scope), so @expat is exercised only in a scratch copy outside the repo; wave 3 must add the alias //third_party/expat:expat -> @expat//:expat.
confidence: high
started: 2026-12-07T06:40:00Z
finished: 2026-12-07T06:50:00Z
timestamp: 2026-12-07T06:50:00Z
---
## Evidence
- inbox: empty (drained at start and before done)
- pin: https://github.com/libexpat/libexpat/releases/download/R_2_7_1/expat-2.7.1.tar.xz sha256 354552544b8f99012e5062f7d570ec77f14b412a3ff5c7d8d0dae62c0d217c30 recomputed with sha256sum -> exit 0
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat build --jobs=2 //third_party/expat:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat test --jobs=2 //third_party:verify_expat -> exit 0 (1/1 PASSED)
- external scratch (MODULE wired only in /var/lib/opencode/.cache/harness-bazel/w2-expat-exttest-repo): bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat-exttest build --jobs=2 @expat//:expat -> exit 0; produced libexpat.a (current ar archive, xmlparse/xmlrole/xmltok .pic.o, ELF ARM aarch64); //expat_linktest:expat_linktest depending on @expat//:expat with -static -> exit 0, statically linked aarch64 ELF
- disconfirming: @expat is NOT wired in the delivered workspace (MODULE.bazel is wave 3 scope), so the external library was not built from the repo tree itself; the scratch-copy proof is outside the delivered tree. The first scratch build failed (exit 1) with a missing xmltok_impl.c include until it was declared as a textual_hdr.
- produced: third_party/expat/pin.json, third_party/expat/expat-module-extension.bzl, third_party/expat/BUILD.bazel
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/expat:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat build --jobs=2 //third_party/expat:all | 0 |
| //third_party:verify_expat | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat test --jobs=2 //third_party:verify_expat | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
