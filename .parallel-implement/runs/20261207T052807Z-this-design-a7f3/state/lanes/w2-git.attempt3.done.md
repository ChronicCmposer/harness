---
lane: w2-git
wave: 2
attempt: 3
status: complete
assumptions: Git 2.56.1 is a source-only pin with sha256 verified locally. The musl libc regex lacks REG_STARTEND, so the generated BUILD selects git's bundled GNU regex via NO_REGEX=NeedsStartEnd and a dedicated git_regex cc_library built with -DGAWK -DNO_MBSUPPORT; the bundled compat/regex/regex.h therefore provides REG_STARTEND and precedes the toolchain <regex.h>. The four headers upstream normally generates at build time (command-list.h, config-list.h, hook-list.h, version-def.h) stay committed under third_party/git/overlay and are installed verbatim at the external repo root; the rendered BUILD uses only cc_library and cc_binary and contains no genrule. Wave 3 has wired @zlib//:zlib and the @git alias, so the hermetic musl build was exercised in the real repo, not a scratch trial.
confidence: high
started: 2026-12-07T08:18:00Z
finished: 2026-12-07T08:24:00Z
timestamp: 2026-12-07T08:24:00Z
---
## Evidence
- inbox: empty (drained at start, after steps, before done)
- escalation read: inbox/orchestrator/w3-module-20261207T081731Z-git-musl-regstartend.md — hermetic musl <regex.h> lacks REG_STARTEND
- root cause confirmed in the extracted 2.56.1 tree: compat/regex/regex.h defines REG_STARTEND (1 << 2); Makefile builds compat/regex/regex.o with -DGAWK -DNO_MBSUPPORT under NO_REGEX; regex.c textually includes regcomp.c, regexec.c, and regex_internal.c
- grep: grep -rn genrule third_party/git -> no output, exit 1
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git3 build --jobs=4 //third_party/git:git -> exit 0 (4504 actions)
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git3 test --jobs=4 //third_party:verify_git -> exit 0 (1/1 PASSED)
- static proof: file bazel-bin/external/+git+git/git -> "ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked, BuildID[sha1]=4dc85efadcb5e316b7a858f22aa299f0adbf223f, not stripped"
- dynamic proof: readelf -d bazel-bin/external/+git+git/git -> "There is no dynamic section in this file." (no NEEDED)
- version proof: ./git --version -> "git version 2.56.1", exit 0
- full build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module build --jobs=4 //... -> exit 0 (41/41 targets)
- full tests: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module test --jobs=4 //third_party/... -> exit 0 (18/18 tests pass)
- produced: third_party/git/pin.json third_party/git/git-module-extension.bzl third_party/git/BUILD.bazel third_party/git/overlay/command-list.h third_party/git/overlay/config-list.h third_party/git/overlay/hook-list.h third_party/git/overlay/version-def.h
- disconfirming: none; the real wired repo built the static musl aarch64 binary and the verifier suite passed. Note the bundled regex is compiled under `-DGAWK -DNO_MBSUPPORT` by design (matching upstream's compat/regex rule), so mb/wc support in regex is intentionally off.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/git:git | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git3 build --jobs=4 //third_party/git:git | 0 |
| //third_party:verify_git | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git3 test --jobs=4 //third_party:verify_git | 0 |
| //... (w3-module) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module build --jobs=4 //... | 0 |
| //third_party/... (w3-module tests) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module test --jobs=4 //third_party/... | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
