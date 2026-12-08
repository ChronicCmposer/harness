---
lane: w2-git
wave: 2
attempt: 2
status: complete
assumptions: Git 2.56.1 is a source-only pin with sha256 verified locally. The four headers upstream normally generates at build time (command-list.h, config-list.h, hook-list.h, version-def.h) are committed under third_party/git/overlay and installed verbatim at the external repo root by the extension's overlay attr; the rendered BUILD uses only cc_library and cc_binary and contains no genrule. The build depends on @zlib//:zlib, so wave 3 must wire the zlib module before bazel build //... can resolve @git//:git. The scratch end-to-end trial used the host gcc toolchain and a local zlib stub, not the registered musl LLVM toolchain.
confidence: high
started: 2026-12-07T06:58:00Z
finished: 2026-12-07T07:03:30Z
timestamp: 2026-12-07T07:03:30Z
---
## Evidence
- inbox: empty (drained at start, after steps, before done)
- pin hash: sha256sum git-2.56.1.tar.xz -> f0b0bf89264b9bd2e1c640363e7529643989da76281600473c50745cd34a607f, exit 0 (matches assigned pin)
- header generation (outside the repo, fresh extract of the pinned tarball): tools/generate-cmdlist.sh (with --exclude-program git-http-fetch/git-http-push to match -DNO_CURL), tools/generate-configlist.sh, tools/generate-hooklist.sh, and GIT-VERSION-GEN over version-def.h.in -> exit 0 each; committed under third_party/git/overlay/ with sha256 command-list.h 9384a5ce685424abcb411bada9f92940fbb64aa86b138d8396387eb3cf78ab00, config-list.h b167655b95e5aec74107413ba10aa005fd5cbb611edd23bfef9ae289de93b5c3, hook-list.h 8f588c9f8c091950df9fe154fb66b3f482eedc1543de41bdec65f7ba687c3785, version-def.h aba2ec48e8dc51e27732aa3ea2a68225fde7cd1488163bf4c96a6487023e997e
- grep: grep -rn genrule third_party/git -> no output, exit 1
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git build --jobs=2 //third_party/git:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git test --jobs=2 //third_party:verify_git -> exit 0 (1/1 PASSED)
- scratch external build: refreshed /var/lib/opencode/.cache/harness-bazel/w2-git-trial and ran bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git-trial-out build --jobs=2 @git//:git -> exit 0 (430 actions); installed root headers present at the external repo root
- scratch static proof: file bazel-bin/external/+git+git/git -> "ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked, for GNU/Linux 3.7.0"; ./git --version -> "git version 2.56.1", exit 0; ./git --exec-path -> /usr/libexec/git-core, exit 0
- produced: third_party/git/pin.json, third_party/git/git-module-extension.bzl, third_party/git/BUILD.bazel, third_party/git/overlay/command-list.h, third_party/git/overlay/config-list.h, third_party/git/overlay/hook-list.h, third_party/git/overlay/version-def.h
- disconfirming: the real repository's @git repo was NOT exercised because wave 3 has not wired MODULE.bazel; the trial used a scratch MODULE and a local zlib stub, and compiled with the host gcc toolchain, not the registered zero-sysroot LLVM musl toolchain. The musl cross-build and the @zlib//:zlib interface remain unproven in this lane. Bazel 9.3.3 exposes repository-rule label attrs as a Label with no `.files`, so the install loop enumerates the overlay directory via ctx.path(...).readdir() instead of the directive's ctx.attr.overlay.files.to_list(); this is the same install semantics. //third_party/git:all selects only the overlay filegroup by design (the package exports files), so the verifier and scratch trial, not that build, validate the extension.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/git:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git build --jobs=2 //third_party/git:all | 0 |
| //third_party:verify_git | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git test --jobs=2 //third_party:verify_git | 0 |
| @git//:git (scratch trial) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git-trial-out build --jobs=2 @git//:git | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
