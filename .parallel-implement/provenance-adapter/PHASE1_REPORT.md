# Phase 1 Report — Build Wiring and Adapter Core

## Files changed / created

Created:
- `third_party/git/provenance/provenance.h`
- `third_party/git/provenance/provenance.c`
- `.parallel-implement/provenance-adapter/DEFECTS.md`
- `.parallel-implement/provenance-adapter/PHASE1_REPORT.md`

Modified:
- `third_party/git/git-module-extension.bzl`
  - Added `provenance` label attribute defaulting to `//third_party/git:provenance_sources`.
  - Installs only `provenance.c` and `provenance.h` flat at the `@git` repo root.
  - Generates `cc_library(name = "git_provenance", srcs = ["provenance.c"], hdrs = ["provenance.h"], copts = _COMMON_COPTS, linkstatic = True, deps = [":git_lib"])`.
- `third_party/git/BUILD.bazel`
  - Added `provenance_sources` filegroup (`provenance/provenance.c`, `provenance/provenance.h`).
  - Added public alias `provenance` -> `@git//:git_provenance`.
  - Preserved existing aliases, overlay filegroup, and exports.

## API / build wiring confirmation

`provenance.h` exposes the exact required C/C++-compatible API:
`harness_git_init`, `harness_git_preflight`, `harness_git_stable_commit`,
`harness_git_stable_tag`, `harness_git_deinit`, with return-code and buffer
documentation (`0` success, `1` unavailable/`"unknown"`, `-1` real error).

`provenance.c` implementation highlights:
- `harness_git_init`: validates args, initializes Git runtime once via `init_git`
  with a stable argv, snapshots/restores tracked Git environment variables,
  saves cwd, discovers via `setup_git_directory_gently`, restores cwd on success
  and failure, records initialized state. Repeated init while active returns `-1`;
  after `harness_git_deinit()` repository state can be cleanly reinitialized.
- `harness_git_deinit`: idempotent; clears repository state and restores env.
- `harness_git_stable_commit`: resolves `HEAD` with `get_main_ref_store` +
  `refs_resolve_ref_unsafe` + `oid_to_hex_r`, rejects broken/null refs and small
  output buffers.
- `harness_git_stable_tag`: iterates `refs/tags/` with
  `REFS_FOR_EACH_INCLUDE_BROKEN`, checks `odb_read_object_info == OBJ_TAG`,
  peels via `reference_get_peeled_oid` (fallback to `ref->oid`), and returns the
  exact tag only when exactly one annotated tag peels to HEAD; otherwise writes
  `"unknown"` and returns `1`.
- `harness_git_preflight`: returns `-1` with clear "preflight not implemented in
  Phase 1" message.
- No `system()`, no shell execution, no permanent tests added.

## Verification commands, exit codes, output snippets

1. `bazel build --workspace_status_command=/bin/true //third_party/git:provenance`
   - Exit code: `0`
   - Output: `Target @@+git+git//:git_provenance up-to-date: bazel-bin/external/+git+git/libgit_provenance.a` / `Build completed successfully`

2. `bazel query --output=label '@git//:git_provenance'`
   - Exit code: `0`
   - Output: `@git//:git_provenance`

3. Generated `@git/BUILD.bazel` inspection
   - Exit code: `0`
   - Snippet:
     ```
     149:    name = "git_provenance",
     150-    srcs = ["provenance.c"],
     151-    hdrs = ["provenance.h"],
     152-    copts = _COMMON_COPTS,
     153-    linkstatic = True,
     154-    deps = [":git_lib"],
     155-)
     ```
   - Also confirmed `@git/provenance.c` and `@git/provenance.h` installed flat.

4. `bazel build --workspace_status_command=/bin/true //third_party/git/... //tools/workspace_status:workspace_status`
   - Exit code: `0`
   - Output: `Found 8 targets... Build completed successfully`

5. `bazel build --workspace_status_command=/bin/true //:harness_opencode_arm64_deployment //:publish`
   - Exit code: `0`
   - Output: `Found 2 targets... Build completed successfully`

6. No `.sh` files added under changed files
   - `git status --short | grep '\.sh$'` -> no output; `no-new-sh`
   - Changed files are only `.c`, `.h`, `.bzl`, `BUILD.bazel`, and report `.md`.

7. Unrelated working-tree changes preserved
   - `git status --short` still reports pre-existing modified/untracked files
     outside `third_party/git`; `git diff --stat` shows 19 files changed overall,
     with only `third_party/git/BUILD.bazel` and
     `third_party/git/git-module-extension.bzl` modified by this phase.

## Review findings + classifications

Reviewed full diff of:
- `third_party/git/provenance/provenance.h`
- `third_party/git/provenance/provenance.c`
- `third_party/git/git-module-extension.bzl`
- `third_party/git/BUILD.bazel`

Findings (details in `DEFECTS.md`):
- D1 Medium — preflight intentionally not implemented in Phase 1 (accepted, Phase 2 owns strict checks).
- D2 Medium — Bazel repository-rule label attrs are `Label`s without `ctx.files`; extension resolves the two allowlisted source labels with `same_package_label` from the required `provenance_sources` label. Resolved within Phase 1; documented deviation.
- D3 Low — Git internals may emit warnings or `die()` on malformed repository metadata; adapter itself never prints to stderr. Accepted limitation.
- D4 Info — process-global Git runtime initialized once and preserved; re-init after deinit supported; repeated active init fails clearly. Documented.
- D5 Info — pre-existing unrelated dirty files left untouched.

No High/Critical defects remain. No High/Medium code defects requiring Phase 1 fixes were found in the adapter logic.

## Deviations from handoff

- Repository-rule installation cannot enumerate the `provenance_sources`
  filegroup from `repository_ctx` because `ctx.attr.provenance` is a `Label` and
  `ctx.files` does not exist on `repository_ctx`. The extension therefore derives
  `provenance/provenance.c` and `provenance/provenance.h` from the attribute
  label's package via `same_package_label`, still installing only those two
  allowlisted files flat at the external repo root. The required filegroup and
  attribute default are present as specified.
- No other deviations.

## Scope notes

- Phase 2 owns strict preflight checks and the permanent `cc_test`/fixture suite.
- Phase 4 owns `tools/workspace_status` integration (untouched in Phase 1).
