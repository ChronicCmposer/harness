---
lane: w2-bash
wave: 2
attempt: 3
status: complete
assumptions: The twenty bash53 patches apply in lexical 001..020 order with -p0; the configure/make outputs committed under overlay/ (with USING_BASH_MALLOC and HAVE_ARC4RANDOM disabled for static musl) are sufficient for a real cc_binary; the extension installs overlay files with ctx.file/ctx.read and renders BUILD once.
confidence: high
started: 2026-12-07T07:00:00Z
finished: 2026-12-07T07:13:46Z
timestamp: 2026-12-07T07:13:46Z
---
## Evidence
- inbox: empty
- scratch build: base extracted, patches 001..020 applied with -p0, ./configure --enable-static-link --disable-nls + make once with the repository hermetic clang, -static -> static bash 5.3.20(1)-release.
- overlay: 57 committed configure/make outputs under third_party/bash/overlay (config.h, config-top.h, config-bot.h, buildconf.h, pathnames.h, version.h, signames.h, lsignames.h, syntax.c, y.tab.c, y.tab.h, builtins/builtins.c, builtins/builtext.h, builtins/pipesize.h, 42 builtins/<name>.c from mkbuiltins, buildflags.h).
- grep -rn genrule third_party/bash -> no matches, exit 1.
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash build --jobs=2 //third_party/bash:all -> exit 0.
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash test --jobs=2 //third_party:verify_bash -> PASSED, exit 0.
- external proof: scratch module outside the repo using this extension; bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-bash-exttest-ob build --jobs=4 @bash//:bash -> exit 0; file -> statically linked aarch64 ELF; --version -> GNU bash, version 5.3.20(1)-release (aarch64-unknown-linux-gnu).
- produced: third_party/bash/pin.json third_party/bash/bash-module-extension.bzl third_party/bash/BUILD.bazel third_party/bash/README.md third_party/bash/overlay/buildconf.h third_party/bash/overlay/buildflags.h third_party/bash/overlay/builtins/alias.c third_party/bash/overlay/builtins/bind.c third_party/bash/overlay/builtins/break.c third_party/bash/overlay/builtins/builtext.h third_party/bash/overlay/builtins/builtin.c third_party/bash/overlay/builtins/builtins.c third_party/bash/overlay/builtins/caller.c third_party/bash/overlay/builtins/cd.c third_party/bash/overlay/builtins/colon.c third_party/bash/overlay/builtins/command.c third_party/bash/overlay/builtins/complete.c third_party/bash/overlay/builtins/declare.c third_party/bash/overlay/builtins/echo.c third_party/bash/overlay/builtins/enable.c third_party/bash/overlay/builtins/eval.c third_party/bash/overlay/builtins/exec.c third_party/bash/overlay/builtins/exit.c third_party/bash/overlay/builtins/fc.c third_party/bash/overlay/builtins/fg_bg.c third_party/bash/overlay/builtins/getopts.c third_party/bash/overlay/builtins/hash.c third_party/bash/overlay/builtins/help.c third_party/bash/overlay/builtins/history.c third_party/bash/overlay/builtins/jobs.c third_party/bash/overlay/builtins/kill.c third_party/bash/overlay/builtins/let.c third_party/bash/overlay/builtins/mapfile.c third_party/bash/overlay/builtins/pipesize.h third_party/bash/overlay/builtins/printf.c third_party/bash/overlay/builtins/pushd.c third_party/bash/overlay/builtins/read.c third_party/bash/overlay/builtins/return.c third_party/bash/overlay/builtins/set.c third_party/bash/overlay/builtins/setattr.c third_party/bash/overlay/builtins/shift.c third_party/bash/overlay/builtins/shopt.c third_party/bash/overlay/builtins/source.c third_party/bash/overlay/builtins/suspend.c third_party/bash/overlay/builtins/test.c third_party/bash/overlay/builtins/times.c third_party/bash/overlay/builtins/trap.c third_party/bash/overlay/builtins/type.c third_party/bash/overlay/builtins/ulimit.c third_party/bash/overlay/builtins/umask.c third_party/bash/overlay/builtins/wait.c third_party/bash/overlay/config-bot.h third_party/bash/overlay/config-top.h third_party/bash/overlay/config.h third_party/bash/overlay/lsignames.h third_party/bash/overlay/pathnames.h third_party/bash/overlay/signames.h third_party/bash/overlay/syntax.c third_party/bash/overlay/version.h third_party/bash/overlay/y.tab.c third_party/bash/overlay/y.tab.h
- disconfirming: rules_cc cc_binary has no hdrs attribute, so the generated headers are declared by a cc_library(name = "bash_headers", hdrs = glob([...])) that the cc_binary depends on instead of an hdrs attribute on cc_binary. The committed config.h carries two documented musl-target edits (USING_BASH_MALLOC, HAVE_ARC4RANDOM) versus the host configure result. Not checked: macOS/Windows, a second toolchain, and an interactive shell session beyond --version.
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
