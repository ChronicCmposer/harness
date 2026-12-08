---
lane: w2-git
wave: 2
attempt: 1
status: complete
assumptions: Git 2.56.1 is a source-only pin with sha256 verified locally. The generated external BUILD is a real static `cc_binary` named `git` built from the pinned sources; a genrule only reproduces the four upstream-generated headers (command-list.h, config-list.h, hook-list.h, version-def.h). The build depends on `@zlib//:zlib`, so wave 3 must wire the zlib module before `bazel build //...` can resolve `@git//:git`. The scratch end-to-end trial used the host gcc toolchain and a local zlib stub, not the registered musl LLVM toolchain; staticness was verified with `file`, and the binary was executed.
confidence: high
started: 2026-12-07T06:20:00Z
finished: 2026-12-07T06:38:00Z
timestamp: 2026-12-07T06:38:00Z
---
## Evidence
- inbox: empty (drained at start, after steps, before done)
- pin hash: sha256sum git-2.56.1.tar.xz -> f0b0bf89264b9bd2e1c640363e7529643989da76281600473c50745cd34a607f, exit 0 (matches assigned pin)
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git build --jobs=2 //third_party/git:all -> exit 0 (0 targets; package only exports files)
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git test --jobs=2 //third_party:verify_git -> exit 0 (1/1 PASSED)
- scratch external build: copied third_party/git into /var/lib/opencode/.cache/harness-bazel/w2-git-trial, added a local zlib module and wired the extension; bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-git-trial-out build --jobs=2 @git//:git -> exit 0 (429 actions)
- scratch static proof: file bazel-bin/external/+git+git/git -> "ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked"; ./git --version -> "git version 2.56.1", exit 0; ./git --exec-path -> /usr/libexec/git-core, exit 0
- produced: third_party/git/pin.json, third_party/git/git-module-extension.bzl, third_party/git/BUILD.bazel
- disconfirming: the real repository's @git repo was NOT exercised because wave 3 has not wired MODULE.bazel; the trial used a scratch MODULE and a local zlib stub. The trial compiled with the host gcc toolchain, not the registered zero-sysroot LLVM musl toolchain, so the musl cross-build and the `@zlib//:zlib` interface are unproven in this lane. The packet's `bazel --output_base=... --jobs=2 build` form is invalid ("Unknown startup option", exit 2); the valid command-option order `bazel --output_base=... build --jobs=2` was used.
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
