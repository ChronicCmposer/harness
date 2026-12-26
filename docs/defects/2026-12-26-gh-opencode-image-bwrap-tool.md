# Defect Log — GitHub CLI in the image and hermetic bwrap test tool (2026-12-26)

Scope reviewed: `third_party/gh/` pin and repository rule; `/bin/gh` in
`rootfs_base`; `third_party/licenses/README.md`; `core/BUILD.bazel`
(`harness_rootfs` XDG directories and `harness_image` XDG environment);
`third_party/bubblewrap/` pinned Debian packages and repository rule;
`//tools/bwrap` Go launcher; the four bwrap-dependent tests and their shared
argument builders; documentation updates (`AGENTS.md`, `README.md`,
`third_party/README.md`, `third_party/cpython/README.md`, `tools/README.md`).

| ID | Severity | Category | Status | Evidence | Description | Resolution / next step |
|----|----------|----------|--------|----------|-------------|-------------------------|
| H-GH-1 | Low | test tool wrapper | fixed | `bazel run //tools/bwrap -- --version` now prints `bubblewrap 0.8.0` and exits 0; `TestResolveRepoRootFromExecutableRunfilesDir` covers a binary whose runfiles directory is the sibling `<exe>.runfiles` layout. | The executable-relative fallback in `//tools/bwrap` searched only ancestor directories and missed Bazel's generated `<exe>.runfiles` directory and `_manifest` suffix layout for `bazel run` targets. | Added executable-relative `path + ".runfiles"` and `path + ".runfiles_manifest"` probes before the ancestor walk; `//tools/bwrap:bwrap_test` passes and the image/runtime tests run through the wrapper without a host `bwrap`. |
| H-GH-2 | Info | verification environment | noted | `bazel build //...` first failed with the pre-existing workspace-status bootstrap output-dir quirk (`bazel-bin/third_party/workspace-tools/workspace_status: No such file or directory`); after the documented bootstrap/build, plain `bazel build //...` completed successfully with 317 targets. | This is the same pre-existing environment/bootstrap issue recorded as H-BUMP-2, not a regression from this spec. | No code change; documented bootstrap remains in `AGENTS.md` and `README.md`. |

No Critical, High, Medium, or Low defects remain in the new implementation.

## Verification evidence

- `bazel build //...` — completed successfully, 317 targets (`//core:opencode_image`,
  `//core:harness_image`, deployment archives, all third-party verifiers included).
- `bazel test --workspace_status_command=/bin/true //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results --test_output=errors`
  — `Executed 116 out of 116 tests: 116 tests pass`, including:
  - `//core:opencode_image_test` (asserts `/bin/gh --version` = 2.108.0 and that
    `gh` resolves its config directory to `/config/gh` under the image's
    `XDG_CONFIG_HOME=/config`, without `GH_CONFIG_DIR`; runs all binaries under
    the Bazel-provided `//tools/bwrap`);
  - `//core:opencode_mount_test`, `//core:playwright_image_test`, and
    `//third_party/brave-search-mcp:runtime_test` (all under `//tools/bwrap`);
  - `//core:opencode_image_strip_test` (now checks `bin/gh` is present and has
    no symbol/debug sections);
  - `//third_party:verify_gh` and `//third_party:verify_bubblewrap` (pin
    schema, upstream hashes, and verifier constraints pass);
  - `//tools/bwrap:bwrap_test`.
- `bazel run //tools:verify` — exited 0; built all targets and reported
  `Executed 0 out of 114 tests: 114 tests pass` (cached from the full run).
- `//core:harness_image` inspection: image config contains
  `XDG_CACHE_HOME=/cache`, `XDG_CONFIG_HOME=/config`, `XDG_DATA_HOME=/data`,
  `XDG_STATE_HOME=/state`; `harness_rootfs` tarball contains `bin/gh` (mode
  `0555`) plus `cache/`, `config/`, `data/`, `state/` directories (mode `0755`).
- `//core:opencode_image_strip_test` and `//core:rootfs_git_test` assert the
  `bin/gh` `0555` mode and stripped ELF state; `git diff --check` reports no
  whitespace errors.
