# Parallel deployments defect log

Date: 2026-12-18
Scope: Phase 1 — split the deployment packaging into two parallel archives
(`//:harness_opencode_arm64_deployment` without the DeepSeek harness image and
`//:harness_deepseek_arm64_deployment` with only `BUILD-INFO.txt` and
`deepseek-harness-container.tar`) and update the single `//:publish` target to
publish both archives.

## Phase 1 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| — | — | — | — | — | No defects found in Phase 1 scope. | No action required. |

No defects were found in Phase 1 scope. The OpenCode archive removes only
`deepseek-harness-container.tar` and retains `deploy`, all five OpenCode plugin
archives, `plugins/index.json`, both config files, `opencode-container.tar`,
and `BUILD-INFO.txt`; the DeepSeek archive contains exactly `BUILD-INFO.txt`
and `deepseek-harness-container.tar`; `//:publish` runfiles include both
archive basenames; the Starlark no-comments lint passes; and
`git diff --check` is clean.

## Phase 2 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| — | — | — | — | — | No defects found in Phase 2 scope. | No action required. |

No defects were found in Phase 2 scope. `deploy/README.md` documents two
parallel archive layouts matching `BUILD.bazel` and the built tarballs:
`harness-opencode-arm64-deployment.tar.gz` (`deploy` mode `0755`, five OpenCode
plugin archives, `plugins/index.json`, both config files,
`opencode-container.tar`, `BUILD-INFO.txt`, no
`deepseek-harness-container.tar`) and `harness-deepseek-arm64-deployment.tar.gz`
(only `deepseek-harness-container.tar` and `BUILD-INFO.txt`, marked minimal).
`README.md` names both release targets, builds both in the strict release
command, documents `//:publish` over both archives, and uses planned `v0.2.0`
tag wording without claiming release commands ran. `AGENTS.md` is consistent.
The stale-reference grep shows no old single-combined-archive claim; `git
diff --check` is clean; and no code, tests, scripts, or build files were
changed in Phase 2.

## Phase 3 verification and review

Verification run on 2026-12-18 from `/var/lib/opencode/dev/harness` (HEAD
`c16eea39d1e91d5d3f3c1ae4befaa188d61b29ff`, `v0.1.0` peeled to
`99beabf912a6eff72b62ae9bb4bb505d6ba784c2`; both unchanged).

### Commands and exit codes

| Command | Exit | Result |
| --- | --- | --- |
| `bazel build //...` | 0 | Analyzed 152 targets; build completed successfully |
| `bazel test //...` | 0 | 41 test targets pass |
| `bazel test //tools/lint/starlark:no_comments` | 0 | 1 test passes |
| `bazel run //tools:verify` | 0 | Verify runs build/test; 38 test targets pass |
| `bazel test //core:opencode_image_test //core:opencode_mount_test --nocache_test_results` | 0 | 2 tests pass fresh (10.8s, 15.5s) |
| `bazel build //:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment //:publish` | 1 on first attempt, 0 on rerun | See PD-D1; rerun built all three targets successfully |
| `tar -tzf bazel-bin/harness-opencode-arm64-deployment.tar.gz` | 0 | Membership below |
| `tar -tzf bazel-bin/harness-deepseek-arm64-deployment.tar.gz` | 0 | Membership below |
| `stat -c '%s %n' ...` | 0 | Sizes below |
| `git diff --check` | 0 | Clean |
| `git status --short` | 0 | Only the five expected paths (`M AGENTS.md`, `M BUILD.bazel`, `M README.md`, `M deploy/README.md`, `?? docs/defects/2026-12-18-parallel-deployments.md`) |

The workspace status bootstrap binary was present and runnable
(`bazel-bin/third_party/workspace-tools/workspace_status`, aarch64 ELF; direct
invocation exited 0 printing `STABLE_GIT_TAG v0.0.0` and the 40-zero commit),
so the documented bootstrap command was not needed.

### Archive membership and sizes

`harness-opencode-arm64-deployment.tar.gz` (modes from `tar -tvzf`):
`deploy` (`0755`), `plugins/index.json`, the five plugin archives
(`count-deepseek-tokens`, `current-time`, `direnv`, `magic-context`,
`no-bash-contract`), `config/direnv/direnv.toml`,
`config/cortexkit/magic-context.jsonc`, `opencode-container.tar`, and
`BUILD-INFO.txt` (all non-`deploy` entries `0644`). No
`deepseek-harness-container.tar` (`grep -c` returned 0).

`harness-deepseek-arm64-deployment.tar.gz`: only `BUILD-INFO.txt` (`0644`) and
`deepseek-harness-container.tar` (`0644`).

- OpenCode archive: `217,924,781` bytes (`207.83 MiB`).
- DeepSeek archive: `124,009,761` bytes (`118.26 MiB`).
- Previous combined local `c16eea3` archive baseline: `341,930,315` bytes
  (`326.09 MiB`). The OpenCode archive is smaller by `124,005,534` bytes
  (`118.26 MiB`), roughly the removed `deepseek-harness-container.tar`
  (`124,432,384` bytes uncompressed inside the outer archive). The two split
  archives total `341,934,542` bytes (+`4,227` bytes vs the baseline, tar/gzip
  overhead).

`//:publish` runfiles include `releases/harness-opencode-arm64-deployment.tar.gz`
and `releases/harness-deepseek-arm64-deployment.tar.gz`; `publish/targets.txt`
and the generated `publish_targets.txt` list both
`//:harness_opencode_arm64_deployment` and
`//:harness_deepseek_arm64_deployment`.

`opencode-container.tar` is `196,788,224` bytes with 5 OCI members and manifest
`RepoTags: ["harness/opencode:latest"]`. Its second layer contains CPython
(`626` python path hits, including `usr/bin/python3.15`), and no member matches
`deepseek`.

### Phase 3 review findings

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| PD-D1 | Info | environment/bootstrap | resolved (no code change) | First archive build exited 1: `BazelWorkspaceStatusAction stable-status.txt failed ... bazel-bin/third_party/workspace-tools/workspace_status: not found`; the binary was present/executable and an immediate rerun exited 0. | Transient workspace-status lookpath miss on the first archive invocation; not a regression from Phases 1–2. | Reran the build; succeeded with no source change. |

Independent read-only review performed by the `explore` subagent
(delegation `glorious-brown-finch`): **APPROVE**, no Critical/Major/Minor/
Nitpick findings at >=80% confidence. The orchestrator also reviewed the full
diff. Both passes covered the exact archive split, exact target/archive names,
single `//:publish` listing both archives, docs matching `BUILD.bazel` and tar
memberships/modes, prospective `v0.2.0` release wording with no Phase 4 actions
claimed, no unintended code/core/plugin/deploy changes, no new tests/scripts/
comments, preserved Phase 1/2 work and refs, and preserved Phase 1/2 defect-log
entries.

No Phase 3 code, packaging, or documentation defects were found. No Phase 4
action was taken: no commit, tag, push, strict `--config=release` build, or
`//:publish` run.

## Follow-up documentation fix (2026-12-18)

Scope: documentation-only follow-up on HEAD
`de1ae8af9912334ceb70d3d9b553b5b18873fe2c` (`v0.2.0` already pushed) to make
the canonical release publish invocation
`bazel run --config=release //:publish`.

| ID | severity | category | status | evidence | description | resolution/next step |
| --- | --- | --- | --- | --- | --- | --- |
| PD-D2 | Minor | documentation/staleness | resolved | Pre-fix grep (exit 0) matched `README.md:63` with `` `bazel run //:publish` runs the pinned strict `publish` tool `` and `AGENTS.md:32` with only `//:publish` (no release-config invocation). Post-fix canonical grep `grep -R -n ... -E 'bazel run --config=release //:publish' README.md AGENTS.md deploy/README.md docs` (exit 0) matched `README.md:66` and `AGENTS.md:33`. Post-fix live-doc invocation grep (exit 0) shows plain `bazel run //:publish` only in the explicit warnings at `README.md:72` and `AGENTS.md:35`. | Live release docs documented plain `bazel run //:publish`, which uses the default build configuration and can publish an unstamped (`GIT_TAG=v0.0.0`, 40-zero commit) artifact, not the release invocation. | Updated `README.md` and `AGENTS.md` to document `bazel run --config=release //:publish` as canonical and warn that plain `bazel run //:publish` can publish an unstamped artifact and must not be used for releases; strict-preflight, never-fake-a-tag, and no-bypass language preserved. Review also flagged the stale `planned` release-state wording in both live docs; updated to state that the annotated `v0.2.0` tag is pushed to all configured remotes. Historical defect quotations (including P8-D4 and the CPython cleanup Phase 7 note) were left unchanged. The CPython cleanup log currently has no `CP-D15` entry; this follow-up is recorded here as `PD-D2`. `git diff --check` exit 0; `git status --short` showed only `M AGENTS.md`, `M README.md`, and `M docs/defects/2026-12-18-parallel-deployments.md`. No build, tag, push, or publish was run. |
