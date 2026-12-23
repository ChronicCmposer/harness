---
status: complete
phase: 5
updated: 2026-12-23
---

# Implementation Plan — Strip all non-stripped ELF files in the Harness OpenCode image

## Goal
Make every ELF executable and shared library shipped in `//core:opencode_image` stripped, while preserving runtime behavior, image contents, and a recorded before/after size comparison for the image and each affected binary.

Each phase fits in one context window and ends with implementation verification, review, defect classification, and defect-log update. Before editing, each phase loads its listed skills and follows the repository's no-comments, ownership/mode, and no-unrequested-commit rules. An open Critical or Major defect blocks the next phase. Do not commit, tag, push, publish, deploy, or restart live services unless the user explicitly asks.

## Context & Decisions
| Decision | Rationale | Source |
|----------|-----------|--------|
| Capture the baseline before any edits in `docs/plans/2026-12-23-opencode-image-strip-sizes.md` | The request requires before/after statistics for the image and every affected binary; the current built `//core:opencode_image` layers contain 18 non-stripped ELF files totaling 314,762,000 bytes | `docs/plans/2026-12-23-opencode-image-strip-sizes.md`, `core/BUILD.bazel` |
| Strip Bazel-built source binaries at the producer with `linkopts = ["-Wl,-s"]` | Bash, BusyBox, file, git, jq, OpenSSH, zlib, and the three small core wrappers are all produced by Bazel `cc_binary` rules; the linker flag keeps one artifact per target and ships the stripped artifact directly into the image | `core/BUILD.bazel`, `third_party/bash/bash-module-extension.bzl:342-390`, `third_party/busybox/busybox-module-extension.bzl:172-777`, `third_party/file/file-module-extension.bzl:122-130`, `third_party/git/git-module-extension.bzl:251-274`, `third_party/jq/jq-module-extension.bzl:153-161`, `third_party/openssh-client/openssh-client-module-extension.bzl:438-509`, `third_party/zlib/zlib-module-extension.bzl:115-134` |
| Strip the prebuilt OpenCode binary inside its repository rule with `//third_party/llvm-strip:strip --strip-all`, and pin `stripped_binary_sha256` in `pin.json` | OpenCode v2.6.6 is the only non-stripped prebuilt executable; the existing CPython repository rule already uses this exact pattern and validates both original and stripped hashes | `third_party/opencode/opencode-module-extension.bzl:100-130`, `third_party/opencode/pin.json`, `third_party/cpython/cpython-module-extension.bzl:560-590`, `third_party/cpython/pin.json` |
| Do not modify already-stripped ELF files | `bazelisk`, `browse`, `direnv`, `yq`, `python3.15`, glibc libraries, and `libstdc++.so.6` are already stripped and remain unchanged | `docs/plans/2026-12-23-opencode-image-strip-sizes.md` |
| Add a permanent pure-Go `//core:opencode_image_strip_test` that composes the image layer tars and checks every ELF has no `.symtab` or `.debug_*` sections | Prevents regression without depending on `bwrap` (which is unavailable in this environment) and without adding a heavy libpython link; the test asserts the previously non-stripped paths are present and stripped | `core/opencode_image_test.go`, `core/opencode_deployment_auth_test.go`, `core/BUILD.bazel`, `AGENTS.md` |
| Accept the shared-target side effect for `//core:harness_image` and `//core:playwright_image` | `//core:rootfs_base` and `//third_party/opencode:opencode` are shared; stripping at the producer makes their copies stripped too, avoiding duplicate stripped/unstripped target graphs and keeping the artifact consistent | `core/BUILD.bazel:197-255`, `core/BUILD.bazel:327-470` |
| Record each phase's verification commands, review findings, and defect classification in this plan and `docs/plans/2026-12-23-opencode-image-strip-defects.md` | Keeps the phase contract auditable; phases own implementation, verification, review, and defect classification/logging for their scope | `docs/plans/2026-12-23-opencode-image-strip-defects.md` |

## Baseline size snapshot (2026-12-23, before edits)
Full per-file measurements are in `docs/plans/2026-12-23-opencode-image-strip-sizes.md`.

Image artifacts:

| Artifact | Bytes |
|----------|------:|
| `core/opencode_tarball/tarball.tar` | 204,967,424 |
| `core/opencode_rootfs.tar.gz` | 169,254,559 |
| `core/rootfs_base.tar` | 79,872,000 |
| `third_party/cpython/cpython_runtime_tar.tar` | 35,614,720 |
| `third_party/licenses/licenses_tar.tar` | 92,160 |

ELF summary (35 ELF files in the composed image):

| Classification | Count | Bytes |
|----------------|------:|------:|
| Non-stripped (target of this plan) | 18 | 314,762,000 |
| Already stripped | 17 | 69,350,288 |
| All ELF files | 35 | 384,112,288 |

Target non-stripped files: `/bin/bash`, `/bin/bun`, `/bin/busybox`, `/bin/entrypoint`, `/bin/file`, `/bin/git`, `/bin/git-remote-http`, `/bin/jq`, `/bin/opencode`, `/bin/opencode-shell`, `/bin/scp`, `/bin/sftp`, `/bin/ssh`, `/bin/ssh-add`, `/bin/ssh-agent`, `/bin/ssh-keygen`, `/bin/ssh-keyscan`, and `/lib/aarch64-linux-gnu/libz.so.1`.

## Phase 1: Baseline lock and first-party wrapper binaries [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: nothing.

- [x] **1.1 Load the listed skills and lock the baseline**: re-confirm `docs/plans/2026-12-23-opencode-image-strip-sizes.md` matches the current built `//core:opencode_image` layers before any source edit; record the current `git rev-parse HEAD` (`ed7db13931ba`) alongside the baseline.
- [x] 1.2 Update `core/BUILD.bazel` `cc_binary` `linkopts` for `opencode_entrypoint`, `bun_wrapper`, and `opencode_shell` to include `-Wl,-s` alongside `-static`; leave `harness_entrypoint` and `nativelink_worker_entrypoint` untouched because they are not in the OpenCode image.
- [x] 1.3 Verify the three built outputs with `bazel build //core:opencode_entrypoint //core:bun_wrapper //core:opencode_shell`, inspect them with `file` and `llvm-readelf -S` to confirm `stripped` and no `.symtab`/`.debug_*` sections, and run focused checks `bazel test //core:opencode_password_test //core:rootfs_git_test //core:rootfs_applets_test --nocache_test_results --test_output=errors`.
- [x] 1.4 Review the diff with `code-review`, confirm comment-free source, ownership/modes, and no unrelated edits; classify findings and append `D-01-NN` entries to `.ralph/20261223T091829Z-opencode-image-strip/defects.md` and `docs/plans/2026-12-23-opencode-image-strip-defects.md`.
- [x] 1.5 Record Phase 1 verification evidence in this plan, mark tasks complete, and confirm no open Critical/Major defects.

### Phase 1 verification evidence (2026-12-23)
- Baseline locked before edits at `git rev-parse HEAD` `ed7db13931baf63447d2f1e02c01f36667c6674b` (`ed7db13931ba`); `docs/plans/2026-12-23-opencode-image-strip-sizes.md` remains unchanged (SHA-256 `d825465b6097f6549cf583824ed96cf44fc8ff0d46066258039ca218067a2fac`).
- Baseline layer scan confirmed `//core:opencode_image` artifact sizes (`opencode_tarball/tarball.tar` 204,967,424; `opencode_rootfs.tar.gz` 169,254,559; `rootfs_base.tar` 79,872,000; `cpython_runtime_tar.tar` 35,614,720; `licenses_tar.tar` 92,160) and 35 ELF files: 18 with `.symtab` totaling 314,762,000 bytes and 17 already stripped totaling 69,350,288 bytes, matching the sizes document.
- `core/BUILD.bazel` change is limited to three `linkopts` entries: `opencode_entrypoint`, `opencode_shell`, and `bun_wrapper` now use `["-static", "-Wl,-s"]`; `harness_entrypoint`, `nativelink_worker_entrypoint`, and `opencode_password_test` are untouched.
- Bootstrap after stale `bazel-bin` symlink: `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status` → build completed successfully (no source change).
- `bazel build //core:opencode_entrypoint //core:bun_wrapper //core:opencode_shell` → `Build completed successfully, 10 total actions.` Outputs: `opencode_entrypoint` 67,656 bytes, `bun_wrapper` 15,736 bytes, `opencode_shell` 8,920 bytes.
- `file` reports all three as `ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked, BuildID[sha1]=..., stripped`.
- Host has no `readelf`; the pinned toolchain `external/llvm++llvm_toolchain_minimal+llvm-toolchain-minimal-linux-arm64/bin/llvm-readelf -S` shows section headers containing `.text`, `.rodata`, `.data`, `.bss`, etc., and no `.symtab`, `.debug_*`, or `.zdebug_*` sections on any of the three outputs.
- `bazel test //core:opencode_password_test //core:rootfs_git_test //core:rootfs_applets_test --nocache_test_results --test_output=errors` → `Executed 3 out of 3 tests: 3 tests pass.` (`opencode_password_test` 0.3s, `rootfs_applets_test` 0.1s, `rootfs_git_test` 1.5s).
- Review found only the three intended wrapper edits, comment-free Starlark, `core/BUILD.bazel` ownership/mode `999:992`/`0660`, no `WORKSPACE`, no commits/tags/pushes/deploys/service restarts, and pre-existing untracked docs preserved.
- Defect log: `No defects found.` under Phase 1 in both defect logs; phase gate passed and plan moved to `phase: 2`.

## Phase 2: Small source-built rootfs binaries and `libz.so.1` [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 1.

- [x] 2.1 Load the listed skills and confirm the generated `cc_binary`/`linkshared` rules that produce `bash`, `busybox`, `file`, `jq`, and `zlib_shared`; verify their existing `linkopts` and that no prebuilt archive is involved.
- [x] 2.2 Add `-Wl,-s` to the generated `linkopts` in `third_party/bash/bash-module-extension.bzl`, `third_party/busybox/busybox-module-extension.bzl`, `third_party/file/file-module-extension.bzl`, `third_party/jq/jq-module-extension.bzl`, and `third_party/zlib/zlib-module-extension.bzl` (keep `-Wl,-soname,libz.so.1` on the shared library).
- [x] 2.3 Build `//third_party/bash:bash`, `//third_party/busybox:busybox`, `//third_party/file:file`, `//third_party/jq:jq`, and `//third_party/zlib:shared`; verify each output is `stripped` with `file`/`readelf -S` (no `.symtab`, no `.debug_*`) and preserve `libz.so.1` SONAME.
- [x] 2.4 Run focused smoke checks (`busybox --list`, `bash -c 'echo ok'`, `jq --version`, `file --version`) and `bazel test //core:rootfs_git_test //core:rootfs_applets_test --nocache_test_results --test_output=errors`; record results.
- [x] 2.5 Review with `code-review`, confirm comment-free generated Starlark, ownership/modes, and no behavior changes; classify and log defects as `D-02-NN`, update this plan with verification evidence, and confirm no open Critical/Major defects.

### Phase 2 verification evidence (2026-12-23)
- Confirmed `//third_party/{bash,busybox,file,jq,zlib}` aliases point to generated `@...` rules; all five pins have `"source_only": true` and no `binary` field; generated `cc_binary` rules (`bash`, `busybox`, `file`, `jq`, and `zlib_shared` with `linkshared = True`) compile from pinned source tarballs with no prebuilt archive. Existing `linkopts`: `bash` `["-static"]`, `busybox` `["-static"]`, `file` `["-static", "-lm"]`, `jq` `["-static", "-lm"]`, `zlib_shared` `["-Wl,-soname,libz.so.1"]`.
- Minimal diff appends `-Wl,-s` in each of the five module-extension files while keeping all existing flags: `bash`/`busybox` `["-static", "-Wl,-s"]`, `file`/`jq` `["-static", "-lm", "-Wl,-s"]`, `zlib_shared` `["-Wl,-soname,libz.so.1", "-Wl,-s"]`; source lists, defines, pins, and other rules are unchanged. Generated `BUILD.bazel` files under `external/+{bash+bash,busybox+busybox,file+file,jq+jq,zlib+zlib}` contain the same `linkopts`.
- `bazel build //third_party/bash:bash //third_party/busybox:busybox //third_party/file:file //third_party/jq:jq //third_party/zlib:shared` → `Build completed successfully, 14 total actions.` Outputs: `external/+bash+bash/bash` 1,627,416 bytes; `external/+busybox+busybox/busybox` 2,107,952 bytes; `external/+file+file/file` 358,568 bytes; `external/+jq+jq/jq` 1,166,920 bytes; transitioned `external/+zlib+zlib/libzlib_shared.so` 151,336 bytes.
- `MODULE.bazel.lock` was refreshed by Bazel only for these five extensions (`bzlTransitiveDigest` values for `bash`/`busybox`/`file`/`jq`/`zlib`); no other lock entries changed.
- `file` reports all five as stripped (`ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked, ..., stripped` for the four executables; `ELF 64-bit LSB shared object, ARM aarch64, ..., stripped` for libz). `external/llvm++llvm_toolchain_minimal+llvm-toolchain-minimal-linux-arm64/bin/llvm-readelf -S` shows no `.symtab`, `.debug_*`, or `.zdebug_*` sections on any of the five; the shared library retains `.dynsym`/`.dynstr`.
- `llvm-readelf -d` on the built shared library shows `SONAME` `libz.so.1`; load check `LD_PRELOAD=<libzlib_shared.so> /lib/ld-linux-aarch64.so.1 --list /bin/opencode` lists the library and `LD_PRELOAD=<libzlib_shared.so> /bin/opencode --version` → `opencode v2.6.6` (exit 0).
- Direct smoke checks: `busybox --list` → 404 applet lines; `bash -c 'echo ok'` → `ok`; `jq --version` → `jq-1.7.1`; `file --version` → `file-5.45`, `magic file from /usr/share/misc/magic.mgc`.
- `bazel test //core:rootfs_git_test //core:rootfs_applets_test --nocache_test_results --test_output=errors` → `Executed 2 out of 2 tests: 2 tests pass.` (`rootfs_applets_test` 0.1s, `rootfs_git_test` 1.6s).
- Review found only the five intended `linkopts` additions, preserved flags and SONAME, no added comments, unchanged `0660`/`999:992` ownership/modes, no `WORKSPACE`, no unrelated edits, and no commits/tags/pushes/deploys/service restarts.
- Defect log: `No defects found.` under Phase 2 in both defect logs; phase gate passed and plan moved to `phase: 3`.

## Phase 3: Git and OpenSSH source-built executables [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 2.

- [x] 3.1 Load the listed skills and inspect the generated `cc_binary` rules for `git`, `git-remote-http`, and the seven OpenSSH client programs; confirm each is source-built with `linkopts = ["-static"]`.
- [x] 3.2 Add `-Wl,-s` to the generated `linkopts` in `third_party/git/git-module-extension.bzl` for `git` and `git-remote-http`, and in `third_party/openssh-client/openssh-client-module-extension.bzl` for `ssh`, `scp`, `sftp`, `ssh-add`, `ssh-agent`, `ssh-keygen`, and `ssh-keyscan`.
- [x] 3.3 Build `//core:opencode_rootfs` and inspect the nine binaries in the resulting rootfs with `file`/`readelf` to confirm `stripped`; confirm no `.symtab` or debug sections remain.
- [x] 3.4 Run focused checks: `bazel test //core:rootfs_git_test //core:rootfs_applets_test --nocache_test_results --test_output=errors`; verify `ssh -V` reports OpenSSH_10.6p2, `scp`/`sftp` still embed `/bin/ssh`, and `git --version` plus `git-remote-http` execute correctly.
- [x] 3.5 Review with `code-review`, confirm comment-free sources, ownership/modes, and no behavior changes; classify and log defects as `D-03-NN`, update this plan with verification evidence, and confirm no open Critical/Major defects.

### Phase 3 verification evidence (2026-12-23)
- Confirmed `third_party/git/pin.json` and `third_party/openssh-client/pin.json` both have `"source_only": true` with no `binary` field; aliases resolve to generated `@git//:git`, `@git//:git-remote-http`, and `@openssh_client//:<name>` rules. The generated external `BUILD.bazel` files define all nine as source-built `cc_binary` rules with existing `linkopts = ["-static"]`, compiling from pinned source tarballs with no prebuilt archive.
- Minimal diff appends `-Wl,-s` to the nine `linkopts` (2 in `third_party/git/git-module-extension.bzl` for `git` and `git-remote-http`; 7 in `third_party/openssh-client/openssh-client-module-extension.bzl` for `ssh`, `scp`, `sftp`, `ssh-add`, `ssh-agent`, `ssh-keygen`, `ssh-keyscan`), all now `["-static", "-Wl,-s"]`; source lists, `_COMMON_COPTS` (including `-D_PATH_SSH_PROGRAM=\"/bin/ssh\"`), pins, and other rules are unchanged. `MODULE.bazel.lock` refreshed `bzlTransitiveDigest` for the `git` and `openssh_client` extensions (alongside the five Phase 2 extensions).
- `bazel build //core:opencode_rootfs` (after the Phase 1 workspace-status bootstrap `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status`) → `Build completed successfully, 13 total actions.` Output `bazel-bin/core/opencode_rootfs.tar.gz`.
- Extracted the nine binaries from `bazel-bin/core/opencode_rootfs.tar.gz` into `/tmp/opencode/phase3-inspect`; `file` reports all nine as `ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked, BuildID[sha1]=..., stripped`. Built sizes: `git` 5,617,536; `git-remote-http` 8,651,248; `ssh` 4,636,912; `scp` 365,120; `sftp` 356,600; `ssh-add` 3,987,520; `ssh-agent` 3,938,736; `ssh-keygen` 4,075,752; `ssh-keyscan` 4,188,712 bytes.
- `external/llvm++llvm_toolchain_minimal+llvm-toolchain-minimal-linux-arm64/bin/llvm-readelf -S` on all nine shows no `.symtab`, `.debug_*`, or `.zdebug_*` sections.
- Behavior checks on the extracted binaries: `ssh -V` → `OpenSSH_10.6p2, OpenSSL 3.5.1 1 Jul 2025`; `scp` and `sftp` contain the embedded `/bin/ssh` string; `git --version` → `git version 2.56.1`; `git-remote-http` executes and prints `error: remote-curl: usage: git remote-curl <remote> [<url>]` (exit 1 with no arguments).
- `bazel test //core:rootfs_git_test //core:rootfs_applets_test --nocache_test_results --test_output=errors` → `Executed 2 out of 2 tests: 2 tests pass.` (`rootfs_applets_test` 0.1s, `rootfs_git_test` 0.5s).
- Review found only the nine intended `linkopts` additions, preserved `-static`/source lists/defines/embedded `/bin/ssh` path, no added comments, `0660`/`999:992` ownership/modes, no `WORKSPACE`, no unrelated edits, and no commits/tags/pushes/deploys/service restarts.
- Defect log: `No defects found.` under Phase 3 in both defect logs; phase gate passed and plan moved to `phase: 4`.

## Phase 4: Prebuilt OpenCode v2.6.6 binary [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 3.

- [x] 4.1 Load the listed skills and audit `third_party/opencode/opencode-module-extension.bzl`, `pin.json`, and the CPython strip implementation; confirm the extracted `opencode` binary is the only remaining non-stripped ELF produced by a repository rule.
- [x] 4.2 Add a `strip_tool` repository-rule attribute defaulting to `//third_party/llvm-strip:strip`; after the original `binary_sha256` check, run `llvm-strip --strip-all` on the extracted binary, fail on non-zero status, and verify the resulting hash against a new `stripped_binary_sha256` field in `pin.json` (mirroring the CPython repository rule).
- [x] 4.3 Build `//third_party/opencode:opencode` and verify the produced binary is `stripped` with `file`/`readelf -S`; confirm the pinned stripped hash matches and that the repository rule fails closed on a wrong `stripped_binary_sha256`.
- [x] 4.4 Run focused runtime verification that does not require `bwrap`: `bazel build //core:opencode_rootfs`, extract and run `/bin/opencode --version` if host execution is compatible, and `bazel test //core:opencode_deployment_auth_test --nocache_test_results --test_output=errors`; record the known `bwrap`-dependent `opencode_image_test` limitation separately.
- [x] 4.5 Update the OpenCode image contract docs if needed (`deploy/README.md` or `third_party/opencode/README.md`) to state the shipped binary is stripped; review with `code-review`, classify and log defects as `D-04-NN`, update this plan with verification evidence, and confirm no open Critical/Major defects.

### Phase 4 verification evidence (2026-12-23)
- Audited `third_party/opencode/opencode-module-extension.bzl`, `pin.json`, and the CPython strip implementation (`_parse_pin`, `_strip_tool_path`, hash-verify, strip, re-hash-verify); confirmed the `@opencode//:opencode_bin` `native_binary` wraps the extracted `opencode`, and within the composed `//core:opencode_image` layers the extracted `opencode` (265,145,336 bytes, `file` reports `not stripped`, sha256 `d5eb9afd...`) was the only remaining non-stripped ELF produced by a repository rule; `bazelisk`, `browse`, `direnv`, `yq`, `python3.15`, glibc, and `libstdc++` are already stripped and the source-built Phase 1–3 targets are stripped at their producers.
- `third_party/opencode/opencode-module-extension.bzl` now requires and validates 64 lowercase hex `stripped_binary_sha256`, adds a `strip_tool` repository-rule attribute defaulting to `//third_party/llvm-strip:strip`, runs the tool with `--strip-all` on the extracted binary after the original `binary_sha256` check, fails closed on non-zero strip status, and compares the recomputed sha256 with `pin.json`; `pin.json` pins `stripped_binary_sha256` `a7bafd849c418b47adb4ca8dbeaade92aff6bac2de38c6343dbb45ddf1762e37`; `MODULE.bazel.lock` refreshed only the `opencode` extension `bzlTransitiveDigest`; `third_party/opencode/README.md`, `deploy/README.md`, and the `opencode` pin fixture in `third_party/verifier_test.go` document the stripped pin.
- Bootstrap `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status` → `Build completed successfully, 1 total action`; `bazel build //third_party/opencode:opencode` → `Build completed successfully, 6 total actions.` Output binary 265,095,624 bytes, sha256 `a7bafd849c418b47adb4ca8dbeaade92aff6bac2de38c6343dbb45ddf1762e37`, `file` reports `ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), dynamically linked, interpreter /lib/ld-linux-aarch64.so.1, for GNU/Linux 3.7.0, BuildID[sha1]=575f3e2cbf93171450778aa621b817e388d140aa, stripped`; `llvm-readelf -S` shows no `.symtab`, `.debug_*`, or `.zdebug_*` sections; the binary reports `opencode v2.6.6` (exit 0).
- Determinism: two fresh copies of the archive binary stripped by the pinned `llvm-strip --strip-all` both hashed to `a7bafd849c418b47adb4ca8dbeaade92aff6bac2de38c6343dbb45ddf1762e37`. Failure path: temporarily changing `stripped_binary_sha256` to `f7bafd...` made `bazel build //third_party/opencode:opencode` fail (exit 1) with `third_party/opencode: stripped_binary_sha256 mismatch for "opencode": expected f7bafd..., got a7bafd...`; the pin was restored and the build succeeded.
- `bazel build //core:opencode_rootfs` → `Build completed successfully, 2 total actions.` Extracted `bin/opencode` is 265,095,624 bytes, sha256 `a7bafd...`, `file` reports stripped, and `/bin/opencode --version` prints `opencode v2.6.6` (exit 0).
- `bazel test //core:opencode_deployment_auth_test //third_party:verify_opencode //third_party:verifier_test --nocache_test_results --test_output=errors` → `Executed 3 out of 3 tests: 3 tests pass.` (`opencode_deployment_auth_test` 4.8s, `verifier_test` 0.0s, `verify_opencode` 0.0s).
- `command -v bwrap` → not found; `bazel test //core:opencode_image_test --nocache_test_results --test_output=errors` fails at `opencode_image_test.go:192` with `required tool bwrap (bubblewrap) is not installed` (documented missing host prerequisite, not masked).
- Review found only the intended OpenCode rule/pin/docs/fixture edits, preserved version `2.6.6`/upstream/asset/license docs, fail-closed original-hash/strip-failure/stripped-hash checks, comment-free Starlark and Go, ownership/mode `999:992`/`0660`, no `WORKSPACE`, and no commits/tags/pushes/deploys/service restarts.
- Defect log: `No defects found.` under Phase 4 in both defect logs; phase gate passed and plan moved to `phase: 5`.

## Phase 5: Permanent strip guard, final image statistics, and completion [DONE]
Implementation skills to load before editing: `code-philosophy`, `testing-philosophy`, `code-review`. Review skill: `code-review`.
Depends on: Phase 4.

- [x] 5.1 Load the listed skills and add `core/opencode_image_strip_test.go` plus `//core:opencode_image_strip_test` in `core/BUILD.bazel`: compose the three image layer tars (like `opencode_deployment_auth_test`) and assert every ELF file in the composed image has no `.symtab` and no `.debug_*`/`.zdebug_*` sections, that all 35 expected ELF paths are present, and that the 18 previously non-stripped paths are stripped; keep it pure Go and independent of `bwrap`.
- [x] 5.2 Verify the guard with `bazel test //core:opencode_image_strip_test //core:rootfs_git_test //core:rootfs_applets_test //core:opencode_deployment_auth_test --nocache_test_results --test_output=errors`.
- [x] 5.3 Rebuild `//core:opencode_image`, `//core:opencode_tarball`, and layers; measure final bytes for `opencode_tarball/tarball.tar`, `opencode_rootfs.tar.gz`, `rootfs_base.tar`, and each of the 18 target binaries; append the after stats and before/after deltas to `docs/plans/2026-12-23-opencode-image-strip-sizes.md`.
- [x] 5.4 Run repository gates per `AGENTS.md`: `bazel build //...`, `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results`, and `bazel run //tools:verify`; record the four documented missing-`bwrap` host-prerequisite failures rather than masking them, and report any new failure as a defect.
- [x] 5.5 Audit repository hygiene: comment-free sources, new files owned `999:992` with `0660`/`0770` modes, no `WORKSPACE`, no unrelated edits, docs plan/defect log/size doc synchronized; review the complete diff with `code-review`, classify/log `D-05-NN`, mark this plan complete, and summarize before/after size statistics.

### Phase 5 verification evidence (2026-12-23)
- Added `core/opencode_image_strip_test.go` and `//core:opencode_image_strip_test` in `core/BUILD.bazel` (pure-Go `go_test` with `:opencode_rootfs`, `//third_party/cpython:cpython_runtime_tar`, and `//third_party/licenses:licenses_tar` data/args, no `bwrap`). The test extracts the three layers in image order with the existing Go `extractLayer` helper, walks regular files, identifies ELFs by their magic bytes, opens each with `debug/elf`, and fails on any `.symtab`, `.debug_*`, or `.zdebug_*` section; it also asserts all 35 expected ELF paths and the 18 previously non-stripped target paths are present. No comments were added to the Go or Starlark sources.
- Bootstrap `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status` → `Build completed successfully, 1 total action`; then `bazel test //core:opencode_image_strip_test //core:rootfs_git_test //core:rootfs_applets_test //core:opencode_deployment_auth_test --nocache_test_results --test_output=errors` → `Executed 4 out of 4 tests: 4 tests pass.` (`opencode_deployment_auth_test` 3.5s, `opencode_image_strip_test` 2.6s, `rootfs_applets_test` 0.2s, `rootfs_git_test` 0.8s).
- Rebuilt `//core:opencode_image`, `//core:opencode_rootfs`, `//core:rootfs_base`, `//third_party/cpython:cpython_runtime_tar`, `//third_party/licenses:licenses_tar`, and the OCI tarball output group via `bazel build //core:opencode_image_tar_file` (building `//core:opencode_tarball` alone does not materialize its `tarball` output group). Final measured artifacts: `core/opencode_tarball/tarball.tar` 204,967,424 → 202,895,872 (-2,071,552); `core/opencode_rootfs.tar.gz` 169,254,559 → 167,182,851 (-2,071,708); `core/rootfs_base.tar` 79,872,000 → 71,639,040 (-8,232,960); `third_party/cpython/cpython_runtime_tar.tar` 35,614,720 → 35,614,720 (0); `third_party/licenses/licenses_tar.tar` 92,160 → 92,160 (0). The 18 previously non-stripped ELFs total 314,762,000 → 306,418,264 bytes (-8,343,736); all 35 ELFs total 375,768,552 bytes (down 8,343,736). Per-binary before/after values and deltas are recorded in `docs/plans/2026-12-23-opencode-image-strip-sizes.md`.
- Repository gates: `bazel build //...` → `Build completed successfully, 699 total actions.` (296 targets); `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results --test_output=summary` → `Executed 108 out of 108 tests: 104 tests pass and 4 fail locally.` The four failures are the documented missing-`bwrap` host prerequisite and nothing new: `//core:opencode_image_test` (`opencode_image_test.go:192`), `//core:opencode_mount_test` (`opencode_mount_test.go:105`), `//core:playwright_image_test` (`playwright_image_test.go:217`), and `//third_party/brave-search-mcp:runtime_test` (`runtime_test.go:57`), each reporting `required tool bwrap ... is not installed`. `bazel run //tools:verify` exited 3 after the libpython link guard passed (`5 allowed target(s)`), the 296-target build passed, and the test phase reported the same 4 failures out of 106 tests (102 pass) — `verify: bazel test failed: exit status 3`.
- Hygiene review: only intended Phase 5 files added (plus plan/defect/size docs); no `WORKSPACE`/`WORKSPACE.bazel`; new `core/opencode_image_strip_test.go` and docs are owned `999:992` with mode `0660`; modified files preserve `999:992`/`0660`; `docs` and `docs/plans` remain `999:992`/`0770`; no added comments in Starlark/Go/C; `git diff --check` clean; no commits, tags, pushes, publishes, deploys, or service restarts.
- Review with `code-review` covered the complete diff, final test/build outputs, measurements, and documentation. Defect log: `No defects found.` under Phase 5 in both defect logs; plan complete.

## Notes
- 2026-12-23: Plan created from a full `file` scan of the three layers composing `//core:opencode_image`; baseline captured before any edits.
- 2026-12-23: 18 non-stripped ELF files were identified: 17 executables (including the `bun_wrapper` installed as `/bin/bun`) and `libz.so.1`; 17 other ELF files are already stripped and out of scope.
- 2026-12-23: Local verification cannot rely on `bwrap` because it is unavailable; the permanent regression guard is a pure-Go layer-scanning test, while existing rootfs/package tests execute the binaries directly.
- 2026-12-23: Created Ralph loop run `.ralph/20261223T091829Z-opencode-image-strip` (ralph_loop.py byte-copied from `.ralph/20261222T031542Z-harness-cli/ralph_loop.py`) with five sequential stage prompts `01`–`05`, run-local `implementation-plan.md`/`defects.md`, and an empty `runs/` directory; defect IDs `D-01-NN`–`D-05-NN` map to docs Phases 1–5. `ralph_loop.py --list` enumerates all five stages; not started.
