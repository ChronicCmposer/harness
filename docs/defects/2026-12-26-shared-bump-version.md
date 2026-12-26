# Defect Log — shared bump_version migration (2026-12-26)

Scope reviewed: `tools/bump_version/`, root `//:bump_version`, Harness
`third_party/workspace-tools/` pin/extension/materialization, `README.md`,
`AGENTS.md`, `tools/README.md`, and Harness release-provenance references.

| ID | Severity | Category | Status | Evidence | Description | Resolution / next step |
|----|----------|----------|--------|----------|-------------|-------------------------|
| H-BUMP-1 | Info | release tooling | fixed | `third_party/workspace-tools/pin_*.json` now pin `v0.1.3` (`amd64` sha256 `92bd2baecabb5cb94a11144dc53e0d18ac12be65fbc0dd604bddc5c02eb71cb2`, `arm64` sha256 `8e4bdadbea716ef925d8017280a298c76afa57609dddd4832e7c49b87626d80e`); GitHub release `v0.1.3` assets published with matching digests. | Harness previously had no Harness-specific `bump_version` entrypoint despite the shared tool requiring `--branch main --message-prefix harness`. | Added the stdlib-only Go wrapper at `//tools/bump_version`, root `//:bump_version` alias, pinned `bump_version` export/materialization, and wrapper tests; Harness forwards `--branch main --message-prefix harness` and performs no git logic itself. |
| H-BUMP-2 | Info | verification environment | noted | `bazel run //tools:verify` built 312 targets, linted cleanly, ran 111 tests, and failed only the four `bwrap`-dependent tests later covered by the dedicated `//tools/bwrap` work. The original `bazel run //:bump_version -- --help` failure was later re-diagnosed as wrapper runfiles lookup under Bazel 9 (H-REL-1 in `2026-12-26-harness-release-plugin.md`), not a bootstrap quirk; toggling `--workspace_status_command=/bin/true` isolates the bootstrap path. | The then-current verification environment lacked a host `bwrap`; the wrapper run failure was a real H-REL-1 defect that has now been fixed and regression-tested. | See H-REL-1 for the wrapper fix and tests; bootstrap commands remain documented in `AGENTS.md` and `README.md`. |

No Critical, High, Medium, or Low defects were found in the Harness migration.
