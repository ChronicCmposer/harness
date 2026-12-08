---
lane: w2-expat
wave: 2
attempt: 2
status: complete
assumptions: Expat 2.7.1 is a source-only pin (sha256 354552544b8f99012e5062f7d570ec77f14b412a3ff5c7d8d0dae62c0d217c30, verified in attempt 1). Per operator directive there is no genrule and nothing is generated at fetch time; lib/expat_config.h is a committed overlay file under third_party/expat/overlay/lib/ whose bytes are exactly the former _render_config_header() output (766 bytes). The extension's overlay attribute installs each committed file at its overlay/-relative path via a readdir walk and ctx.file(relative, ctx.read(file)). The generated external BUILD still compiles lib/xmlparse.c, lib/xmlrole.c, lib/xmltok.c into a static cc_library named expat with xmltok_impl.c/xmltok_ns.c as textual_hdrs. The delivered workspace MODULE.bazel is not edited (wave 3 scope), so @expat is exercised only in a scratch copy outside the repo; wave 3 must add alias //third_party/expat:expat -> @expat//:expat.
confidence: high
started: 2026-12-07T07:20:00Z
finished: 2026-12-07T07:23:00Z
timestamp: 2026-12-07T07:23:00Z
---
## Evidence
- inbox: empty (drained at start and before done)
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat build --jobs=2 //third_party/expat:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-expat test --jobs=2 //third_party:verify_expat -> exit 0 (1/1 PASSED)
- grep: grep -rn genrule third_party/expat -> no matches, exit 1
- grep: grep -rn _render_config_header third_party/expat -> no matches, exit 1
- overlay bytes: third_party/expat/overlay/lib/expat_config.h is byte-identical (cmp) to the former _render_config_header() body, 766 bytes
- external scratch (MODULE wired only in /var/lib/opencode/.cache/harness-bazel/w2-expat-exttest-repo, expat package re-synced byte-identical to the repo): bazel build --jobs=2 @expat//:expat -> exit 0, external/+expat+expat/libexpat.a is a current ar archive (xmlparse/xmlrole/xmltok .pic.o); external/+expat+expat/lib/expat_config.h cmp overlay/lib/expat_config.h -> identical; external generated BUILD.bazel contains no genrule; //expat_linktest:expat_linktest (deps @expat//:expat, -static) -> exit 0, ELF 64-bit ARM aarch64 statically linked
- disconfirming: @expat is NOT wired in the delivered workspace (MODULE.bazel is wave 3 scope), so the external library/link proof is in a scratch copy outside the delivered tree. The committed header is the same macro set as attempt 1 (it was never produced by an upstream configure run), so host/target feature-probe fidelity is asserted from that static list, not re-derived here.
- produced: third_party/expat/pin.json third_party/expat/expat-module-extension.bzl third_party/expat/BUILD.bazel third_party/expat/overlay/lib/expat_config.h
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
