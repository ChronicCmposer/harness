# CPython runtime cleanup defect log

Date: 2026-12-17
Scope: Phases 1–6 — expose the prebuilt LLVM `llvm-strip` from the existing
`llvm` 0.8.27 module as `//third_party/llvm-strip:strip`, strip and prune the
fetched CPython runtime to the Option C allowlist, package it at
`/usr/bin/python3.15` and `/usr/lib/python3.15/...`, rename the toolchain to
`musl`, repair the Git renderer verifier, and complete Phase 6 verification and
independent review.

## Phase 1 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-D1 | Info | build/toolchain | deferred | `bazel build //third_party/llvm-strip:strip` exit 0, with warning: `MODULE.bazel:167:39: ... Not imported, but reported as direct dependencies by the extension (may cause the build to fail): llvm-toolchain-minimal-darwin-amd64, llvm-toolchain-minimal-darwin-arm64, llvm-toolchain-minimal-linux-amd64, llvm-toolchain-minimal-windows-amd64, llvm-toolchain-minimal-windows-arm64`. | The `llvm_toolchain_minimal` extension reports additional non-arm64 platform repos that the root module does not import. Phase 1 intentionally imports only `llvm-toolchain-minimal-linux-arm64` per the settled design; the build succeeds and emits only a warning. | Deferred; no Phase 1 change required. If the warning becomes noisy, run `bazel mod tidy` (or import the extra repos) in a later change and inspect the `MODULE.bazel.lock` diff. |

No other defects were found in Phase 1 scope. The initial
`bazel test //tools/lint/starlark:no_comments` exited 1 solely because the
workspace status binary was not materialized (`bazel-bin/third_party/workspace-tools/workspace_status: not found`);
running the documented bootstrap
`bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status`
(exit 0) followed by the lint test (exit 0) resolved it. No Phase 1 change was
needed for this.

## Pre-existing / unrelated issues

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-BASE1 | Medium | test-gap | resolved | Baseline before Phase 4: `bazel test //third_party:verify_git` exit 3 (`third_party/git/git-module-extension.bzl: cannot statically evaluate the _render_build_file template`). After Phase 4: `bazel test //third_party:verify_git` exit 0; `bazel test //third_party:verifier_test` exit 0; `bazel build //third_party/git:git //third_party/git:git-remote-http //third_party/git:hook_samples //third_party/git:template_data` exit 0; generated `_COMMON_COPTS` block diff against pre-change capture exit 0. | Pre-existing Git module-extension verifier failure, unchanged by Phase 1 and explicitly out of Phase 1 scope. | Resolved in Phase 4 by inlining the complete static copts list into the `_render_build_file` triple-quoted template (removing the `git_copts.bzl` load, `_format_common_copts`, `.replace(...)`, and `__GIT_COMMON_COPTS__` placeholder) and deleting the now-unused `third_party/git/git_copts.bzl`. No verifier `extra_srcs` override was needed. |

## Phase 2 review findings

Scope: fetch-time interpreter stripping via `//third_party/llvm-strip:strip`,
`stripped_binary_sha256` pin validation/verification, the Option C stdlib
allowlist, and the generated `interpreter`/`stdlib`/`runtime_files` targets.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-D2 | Medium | build/repository-rule | resolved | Initial build with `strip_tool = attr.label(default = Label("//third_party/llvm-strip:strip"))` and `ctx.path(ctx.attr.strip_tool)` exited 1: `llvm-strip failed for "bin/python3.15": execvp(/var/lib/opencode/dev/harness/third_party/llvm-strip/strip, ...): No such file or directory`. Bazel repository rules only accept plain source-file labels and cannot follow `alias()` targets. | `//third_party/llvm-strip:strip` is an `alias()` to an external source file, so `repository_ctx.path` maps it to a nonexistent main-repo path. | Resolved in Phase 2 by adding `_strip_tool_path`, which tries the wrapper path and, because the wrapper target is an alias, reads the wrapper `BUILD.bazel` and resolves its `actual` label through `ctx.path`. The `strip_tool` attr default remains the Phase 1 wrapper label and no host/coreutils strip is used. Rebuild exit 0. |
| CP-D3 | Medium | verification/trimming | resolved | After rewriting only `_render_build_file`, `find "$OB/external/+cpython+cpython/lib/python3.15" -maxdepth 1 -mindepth 1` still showed `config-*`, `test`, `site-packages`, `ensurepip`, `idlelib`, `tkinter`, `turtledemo`, `pydoc_data`, and `profiling` on disk. | The verification bar requires the excluded stdlib directories to be physically absent from the fetched repository, not merely omitted from generated globs. | Resolved in Phase 2 by adding `_prune_stdlib`, which deletes top-level stdlib directories not in `_STDLIB_PACKAGES` via `ctx.delete` during fetch. Post-fix `find` shows exactly 32 retained directories and 155 top-level files; all nine excluded categories are absent. |

No other defects were found in the Phase 2 diff: the upstream
`binary_sha256` check runs before stripping, the `stripped_binary_sha256` check
runs after stripping, the fetched binary is `24,751,448` bytes with SHA-256
`54b42cb1cbdcb2ae625c5c25b84b01aa878c12f009d38e46da84ffba40e09dc5`,
`@cpython//:all` returns only `interpreter`, `stdlib`, and `runtime_files`, and
`//third_party:verify_cpython`, `//third_party:verifier_test`, and
`//tools/lint/starlark:no_comments` all passed.

## Phase 3 review findings

Scope: move the packaged CPython runtime to `/usr/bin/python3.15` and
`/usr/lib/python3.15/...`, remove the obsolete `cpython` and `check` aliases,
rename the Python toolchain targets from `gnu` to `musl`, and update live
runtime path consumers.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-D4 | Medium | verification/test-path | resolved | First `bazel test //toolchains:python_version_test //core:opencode_image_test //core:opencode_mount_test --nocache_test_results` exited 3 with `opencode_image_test.go:113: CPython runtime /usr/bin/python3.15 is missing from the image: stat /tmp/.../opt/cpython/bin/python3.15: no such file or directory`. | The `os.Stat(filepath.Join(root, ...))` path used a relative string without a leading slash (`"opt/cpython/bin/python3.15"`), so the initial `/opt/cpython/bin/python3.15` replacement missed it. | Resolved in Phase 3 by changing it to `filepath.Join(root, "usr/bin/python3.15")`; re-running the targeted tests exited 0 with all three tests passing. |

No other defects were found in the Phase 3 diff. Verification note: the
literal query forms `bazel query '//toolchains:*musl*'` and
`bazel query '//toolchains:*gnu*'` are not valid Bazel target patterns and
exit 7 (`no such target`) regardless of declared targets; `bazel query
//toolchains:all` (exit 0) confirms the three `..._musl_*` targets exist and no
`..._gnu_*` target exists. The tar contains `usr/bin/python3.15` and 625
`usr/lib/python3.15/...` entries with zero `opt/cpython` entries, and the
live-tree grep for `/opt/cpython` or `python_3_15_2_linux_aarch64_gnu` returns
no matches (exit 1).

## Phase 4 review findings

Scope: repair the pre-existing `//third_party:verify_git` failure by inlining
the Git copts list into the statically evaluable `_render_build_file` template
and deleting the unused `third_party/git/git_copts.bzl`.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-BASE1 | Medium | test-gap | resolved | See Pre-existing / unrelated issues row; `//third_party:verify_git` now passes (exit 0). | Baseline verifier failure fixed in Phase 4 scope. | Fixed by static inline copts template; no `extra_srcs` required. |

No new defects were found in the Phase 4 diff. The inlined list was escaped
one level deeper than the generated BUILD text so that the triple-quoted
Starlark template unescapes to the exact captured `_COMMON_COPTS` block
(the generated block diff against the pre-change capture exits 0), and
`bazel test //tools/lint/starlark:no_comments` exits 0. No live references to
`git_copts.bzl`, `_format_common_copts`, or `__GIT_COMMON_COPTS__` remain in
`third_party` or `MODULE.bazel` (grep exit 1).

## Phase 5 review findings

Scope: update public CPython and release documentation to match the completed
Phases 1–4 runtime cleanup, update the stale unsupported-platform failure
message, and verify no stale live claims remain. Documentation/user-facing text
only except the `cpython-platform.bzl` error string; all changes left
uncommitted.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-D5 | Medium | documentation/staleness | resolved | Pre-fix stale-reference grep (exit 0) matched `third_party/cpython/README.md` lines 29/33/39/56/98, `third_party/cpython/THIRD_PARTY_NOTICES.md` lines 17–21, `third_party/cpython/cpython-platform.bzl` line 2, and `README.md` line 65; post-fix grep (exit 0) matches only `third_party/cpython/cpython-module-extension.bzl:18` (`"//third_party/cpython:cpython-module-extension.bzl"`, a source-file label, not an alias). Documentation consistency spot-check grep exit 0. | Live docs still described the removed full-tree `//third_party/cpython:cpython` and `:check`/`version_check` entrypoints, whole-tree exposure, shipped bundled `pip`/`site-packages`, the old `aarch64_gnu`/`/opt/cpython` assumptions, and "no release tag". | Resolved in Phase 5 by rewriting `third_party/cpython/README.md`, updating `third_party/cpython/NOTICE` and `third_party/cpython/THIRD_PARTY_NOTICES.md` (both `binary_sha256` and `stripped_binary_sha256`, Option C allowlist/pruning, trimmed target contract, `/usr/bin/python3.15` + `/usr/lib/python3.15/...`), and updating `README.md`/`AGENTS.md` to describe the planned annotated `v0.1.0` tag release state. |
| CP-D6 | Minor | user-facing-error | resolved | Pre-fix `third_party/cpython/cpython-platform.bzl:2` named `//third_party/cpython:cpython`; post-fix names `//third_party/cpython:interpreter` and the retained aliases. `bazel test //tools/lint/starlark:no_comments` exit 0. | Unsupported-platform failure message referenced a removed target alias. | Resolved in Phase 5 by updating the `fail(...)` message only; no Starlark comments added and no logic change. |

No functional/code defects were found in the Phase 5 diff. Verification notes:
the stale-reference grep's sole post-fix match is the module-extension source
label `//third_party/cpython:cpython-module-extension.bzl` (not the removed
`cpython` alias), left untouched because Phase 5 does not modify module-extension
logic; the spot-check grep's `PYTHONHOME` hit is the line stating no
`PYTHONHOME` is required. No Phase 6/7 actions or full `//...` build/test gates
were run in Phase 5.

## Phase 6 verification and independent review

Scope: Phase 6 only — run the full repository verification gate, inspect and
measure the final runtime/image artifacts, verify the stripped interpreter,
run live-tree stale-reference and hygiene checks, obtain an independent review
of the complete uncommitted diff, fix real findings, and record evidence.
Phase 7 work (commit, `v0.1.0` tag, push, strict `--config=release`, and
`//:publish`) was not started.

### Verification evidence

| command | exit | result / measurement |
| --- | --- | --- |
| `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status` | 0 | Workspace status bootstrap succeeded. |
| `bazel build //...` | 0 | Initial full build; after Phase 6 review fixes, rerun also exited 0 (`Build completed successfully`). |
| `bazel test //...` | 0 | 41 tests pass. An intermediate run after the first review fix exited 3 solely because `//third_party:verify_cpython` requires a statically evaluable `_render_build_file` template; fixed by restoring the literal template and changing only the runtime `bin` glob to the pinned binary (see CP-D7/CP-D9), then rerun exited 0. |
| `bazel test //core:opencode_image_test //core:opencode_mount_test --nocache_test_results` | 0 | Both host-state image/mount tests passed fresh (4.6s and 9.0s). |
| `bazel run //tools:verify` | 0 | Canonical gate passed. Two earlier invocations transiently exited 1 with `bazel-bin/third_party/workspace-tools/workspace_status: not found` (status 127) despite the binary existing; immediate reruns exited 0 with no code change. |
| `bazel test //tools/lint/starlark:no_comments` | 0 | Starlark no-comments lint passed after Phase 6 edits. |
| `git diff --check` | 0 | No whitespace errors. |
| live stale-reference grep | 0 | Only matches: the source-file label `third_party/cpython/cpython-module-extension.bzl:18` (`//third_party/cpython:cpython-module-extension.bzl`) and historical quotations in `docs/defects/2026-12-17-phase8.md` / this defect log. No live stale `/opt/cpython`, `gnu` toolchain, `version_check`, removed `:cpython`/`:check`, or `git_copts` references. |

Artifact measurements after Phase 6 fixes:

- `bazel-bin/third_party/cpython/cpython_runtime_tar.tar`: `35,614,720`
  bytes (`33.96 MiB`), `629` members.
- Member checks: `0` `opt/cpython` members; `usr/bin/python3.15` present
  (`grep -cx` = 1); `625` `usr/lib/python3.15/` entries; `0` excluded stdlib
  members (`test`, `site-packages`, `ensurepip`, `idlelib`, `tkinter`,
  `turtledemo`, `pydoc_data`, `profiling`, `config-*`).
- Fetched external repo payload: binary `24,751,448` bytes; `lib/python3.15`
  regular-file bytes `10,389,270` across `575` files; final payload
  `35,140,718` bytes (`33.51 MiB`) / `576` files. Compared with the baseline
  `198,100,964` bytes (`188.92 MiB`) / `3,173` files, savings are
  `162,960,246` bytes (`155.41 MiB`, `82.26%`) and `2,597` files
  (`81.85%`); binary alone saves `33,500,480` bytes and the stdlib tree saves
  `129,459,766` bytes.
- `@cpython//:all` contains only `interpreter`, `runtime_files`, `stdlib`;
  `//third_party/cpython:all` contains only `cpython_runtime_tar`,
  `interpreter`, `interpreter_pkg`, `linux_aarch64`, `runtime_files`, `stdlib`,
  `stdlib_pkg`, `unsupported_platform` (no dead `cpython`/`check` aliases).
- Image/deployment outputs from the default build: `opencode_tarball/tarball.tar`
  `196,788,224` bytes, `harness_tarball/tarball.tar` `124,432,384` bytes,
  `harness_opencode_arm64_deployment.tar.gz` `341,930,315` bytes containing
  `opencode-container.tar` (`196,788,224` bytes) and
  `deepseek-harness-container.tar` (`124,432,384` bytes) plus `BUILD-INFO.txt`.
  The OpenCode OCI layer built from `//third_party/cpython:cpython_runtime_tar`
  contains `usr/bin/python3.15`, `625` `usr/lib/python3.15/...` entries, and
  `0` `opt/cpython` entries. The DeepSeek Harness image does not include
  CPython.
- Stripped interpreter: `24,751,448` bytes, SHA-256
  `54b42cb1cbdcb2ae625c5c25b84b01aa878c12f009d38e46da84ffba40e09dc5`
  (matches pin). `file` reports `ELF 64-bit LSB executable, ARM aarch64,
  statically linked, stripped`; `readelf -S` and the prebuilt
  `llvm-readelf -S` report `0` `.symtab`/`.debug_*` sections (only 20 section
  headers, no symbol/debug sections).

### Phase 6 independent review findings

Independent review method: dispatched a read-only `explore` subagent via
`delegate` over the complete uncommitted diff including untracked files
(`/tmp/p6_review_diff.txt` plus direct repository inspection). The review
covered correctness, security, reproducibility, and documentation accuracy.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| CP-D7 | Medium | runtime/packaging | resolved | Generated `runtime_files` glob had `"bin/**"`; fetched `bin/` contains `pip*`, `idle3.15`, `pydoc3.15`, `python3.15-config` and symlinks, contradicting `third_party/cpython/README.md`/`NOTICE`/`THIRD_PARTY_NOTICES.md` claims that only the interpreter and retained stdlib are exposed. | `@cpython//:runtime_files` exposed unpruned upstream `bin/` launchers referencing pruned components; the image tar was unaffected because `interpreter_pkg` uses only `:interpreter`. | Resolved by changing the generated `runtime_files` glob from `"bin/**"` to `"bin/<binary>"` (with the corresponding format argument) and keeping `_render_build_file` statically evaluable; `bazel build //...`, `bazel test //...` (41 pass), targeted image/mount tests, and `bazel run //tools:verify` all exit 0. |
| CP-D8 | Minor | documentation/provenance | resolved | Review found `python/lib/python3.15/LICENSE.txt` cited in `third_party/cpython/README.md`, `NOTICE`, and `THIRD_PARTY_NOTICES.md`; archive layout has `python/install` as the selected install tree. | License provenance path was wrong inside the pinned archive. | Updated all three files to `python/install/lib/python3.15/LICENSE.txt`. |
| CP-D9 | Minor | maintainability/documentation | resolved | The 32-package allowlist and generated globs are duplicated in `cpython-module-extension.bzl`; `//third_party:verify_cpython` rejects a non-literal `_render_build_file` template (intermediate `bazel test //...` exit 3), so the globs cannot be derived from `_STDLIB_PACKAGES` at load time. | Bump instructions only said to update the allowlist, which could silently omit a new package from generated globs; duplication is a latent maintenance trap under the verifier's static-template requirement. | Resolved by documenting the required updates to `_STDLIB_PACKAGES`, both glob lists, and the format argument tuple in `third_party/cpython/README.md`, and noting why derivation is not possible; literal template restored and verifier passes. |
| CP-D10 | Minor | reproducibility/documentation | resolved | `third_party/cpython/README.md` bump instructions ran bare `llvm-strip --strip-all` under “pinned tool”, which can resolve a different host binary. | Stripped-hash reproduction command was ambiguous about using the pinned LLVM minimal toolchain. | Clarified the README to require the pinned LLVM minimal `llvm-strip` binary from the fetched `llvm-toolchain-minimal-linux-arm64` repository, not an arbitrary host `llvm-strip`. |
| CP-D11 | Minor | documentation/staleness | resolved | `.bazelrc:9-12` pre-existing comment called pinned CPython a dynamically linked `aarch64-unknown-linux-gnu` artifact while the pin/README/toolchain are statically linked musl. | Stale rationale comment contradicted the musl toolchain rename and static runtime. | Updated the comment to describe the statically linked `aarch64-unknown-linux-musl` artifact; no behavior/config change. |
| CP-D12 | Minor | documentation | resolved | `docs/defects/2026-12-17-cpython-runtime-cleanup.md` header said `Scope: Phase 1 only` after Phases 2–5 had been appended. | Defect-log scope header was stale. | Updated header to cover Phases 1–6 and added this Phase 6 section. |
| CP-D13 | Info | robustness | deferred | Review noted `_strip_tool_path` resolves the wrapper alias by substring-parsing `//third_party/llvm-strip:BUILD.bazel` (`name = "..."` / `actual = "..."`); current build/fetch works. | Known workaround for Bazel repository rules not following alias labels (CP-D2); brittle under benign BUILD reformatting. | Deferred; no Phase 6 change. Future refactor can pass a direct source-file label or toolchain target while preserving the `//third_party/llvm-strip:strip` consumer alias. |
| CP-D14 | Info | documentation/history | documented | Review noted `docs/defects/2026-12-17-phase8.md:33` P8-D4 says README/AGENTS document untagged behavior, while Phase 5 updated live docs to the planned `v0.1.0` tag wording. | Historical Phase 8 log wording is superseded by Phase 5 live docs; Phase 6 must not rewrite historical Phase 8 reports except for direct Phase 6 evidence corrections. | Left `docs/defects/2026-12-17-phase8.md` unchanged per Phase 6 constraint; live README/AGENTS remain prospective about the planned annotated `v0.1.0` tag state. |

No Critical or High severity defects were found in the independent review. The
review's positive checks confirmed fetch ordering and both hash validations,
no host `strip`/PATH/coreutils dependency in the stripping step, Option C
pruning and absence of excluded stdlib packages, the trimmed target surface,
the `/usr/bin/python3.15` + `/usr/lib/python3.15/...` layout with no
`PYTHONHOME`, musl toolchain naming/registration, plugin/core path updates,
Git static copts with no `git_copts.bzl` references, notice/README content
(apart from CP-D8/CP-D9/CP-D10), no new Starlark `#` comments or `.sh`
scripts or secrets, and preservation of all Phase 1–5 plus pre-existing
container-tarball rename changes.

Phase 7 deferred items (not completed in Phase 6): committing the tree,
creating/pushing annotated `v0.1.0` tag and `main`, strict
`bazel build --config=release`, `bazel run //:publish`, and P8-D4
release/publish verification.
