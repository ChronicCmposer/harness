---
name: dependency-update-analysis
description: Use when asked to analyze dependency updates, inventory external dependencies, assess upgrade risk, produce a phased dependency upgrade plan, or create and manage dependency upgrade phase issues on GitHub.
---

# dependency update analysis

Use this workflow to inventory a repository's dependencies, determine which have updates, assess upgrade impact, and turn the results into a phased, agent-executable plan.

## 1. Inventory dependencies

- Collect every dependency source separately:
  - Bazel module dependencies from `MODULE.bazel` (`bazel_dep`).
  - Vendored/pinned third-party packages from `third_party/<name>/pin.json` and `pin_*.json`.
  - Auxiliary pins without `pin.json` (for example workspace tools or linters).
  - Lockfile-pinned package sets (for example `npm.lock.json`) as their own category, not as individual entries.
  - Exclude non-dependency directories such as licenses or vendored tools already covered by a module dependency.
- Count each category with a script rather than manually. Re-check category totals against the full list before reporting a total.
- Record the repo's dependency conventions (pin file fields, module-extension build rendering, shared pins, patches/overlays).

## 2. Check for available updates

- Split the dependency list into evenly sized groups and spawn one minimal subagent per group. Give each subagent exact names, current versions, dependency kind, and pin paths.
- Check upstream sources:
  - Bazel modules: Bazel Central Registry (`https://bcr.bazel.build/modules/<name>/metadata.json`).
  - Crates: `https://crates.io/api/v1/crates/<name>` (read `max_stable_version`; note prereleases separately).
  - Apps/tools/system packages: inspect `pin.json` to find the upstream; use GitHub releases/tags, npm registry, Debian pools/security updates, or vendor release pages.
  - Git-commit pins: compare with default-branch HEAD.
- For each dependency return `name | current | latest_available | status | evidence`.
  - Status: `UPDATE`, `UP_TO_DATE`, or `UNKNOWN`.
  - Mark `UPDATE` only with concrete upstream evidence; note semver-breaking changes and archived/unmaintained projects.
- Have each subagent write its table under `/tmp/opencode/updates_group_<N>.md`; merge into one report and summarize counts per status.

## 3. Assess upgrade impact

- Select all `UPDATE` dependencies and split them into batches of about 10-11 (fewer for tightly coupled stacks), one minimal subagent per batch.
- Instruct each subagent to inspect the repository read-only:
  - Find usage with ripgrep/grep across `BUILD.bazel`, `*.bzl`, module extensions, source files, patches, overlays, deploy/core/tools, and plugin archives.
  - Check upstream changelogs/release notes between current and latest for breaking APIs.
  - Identify cross-pin coupling (shared families such as serde, ICU, syn, futures, RustCrypto, HTTP/TLS stacks), toolchain/MSRV requirements, and patches/overlays needing rebase.
  - For vendor/binary pins, identify what consumes them (image/rootfs, tools, plugin) and re-pinning needs.
- Each subagent returns per dependency: `name | current -> latest | risk | summary`, with risk `HIGH`, `MEDIUM`, or `LOW`.
- Write reports to `/tmp/opencode/impact_batch_<N>.md`; merge into `/tmp/opencode/impact_all.md` and summarize totals and coupled upgrade clusters.

## 4. Build a phased upgrade plan

- Group updates into phases sized so each phase can run in one fresh context window.
- Batch independent low-risk pin wedges; isolate coupled breaking clusters as single landing units (for example syn-3, ICU4X, RustCrypto, axum, SQLite, OpenSSL).
- Order phases by prerequisites: tools/helpers before consumers, shared libraries before dependents, TLS/HTTP stack before clients.
- Mark updates blocked by upstream or toolchain constraints as deferred rather than forcing them into normal phases.
- For each phase include:
  - Goal and dependency list with current -> latest transitions and risk.
  - Execution notes describing couplings, overlay/patch/workflow changes, and likely source patches.
  - Verification and exit criteria.
- Include shared rules in every phase: no commits/tags/pushes/deploys from implementation phases; update both pin files and hard-coded versions/features/edges in module extensions; refresh lockfiles; run the repository's third-party verifier and canonical verification commands.
- Verify every update-eligible dependency appears in exactly one phase.

## 5. Track phases as GitHub issues

- Create one issue per phase, including a baseline/workflow phase if useful.
- Use a stable, searchable convention:
  - Title: `[deps-upgrade][P00]` through `[deps-upgrade][PNN]` with zero-padded phase numbers and a short phase name.
  - Labels: `deps-upgrade` on every issue; use `deps-upgrade:blocked` for deferred phases.
  - Milestone: one named dependency-upgrade milestone containing all phase issues.
- Make each issue self-contained:
  - Header with `Plan ID: deps-upgrade/phase-NN`, order (`NN of total`), dependency keys, and milestone name.
  - Previous/next issue navigation links (create in order, then edit bodies with issue numbers).
  - Full phase content plus the shared execution and verification rules.
- Create with the `gh` CLI. Example pattern:

  ```sh
  gh issue create --repo <owner>/<repo> \
    --title "[deps-upgrade][P05] Phase name" \
    --body-file phase-05.md \
    --label deps-upgrade \
    --milestone "Dependency upgrade plan (YYYY-MM)"
  ```

- Verify the milestone lists all issues and labels match.

## 6. Execute phases with subagents

- For each phase issue, spawn one minimal subagent. The orchestrating agent may organize and sequence prompts, but each subagent must be able to read its task definition directly from the GitHub issue.
- A subagent handles exactly one phase issue, follows its execution notes and shared rules, and reports verification results.
- Do not have implementation phases commit, tag, push, publish, deploy, or restart services unless the user explicitly asks; leave those as manual follow-ups.
- If a phase changes files, keep repository ownership/mode conventions current and run the required verification commands.

## Notes

- Save durable plans and conventions to project memory so future agents can find the milestone, labels, and phase numbering without reconstructing them.
- When opening milestone/issues in the user's browser, use the browse tools; release control and close agent tabs when done.
- Keep reports and intermediate batch files in `/tmp/opencode`; keep the final plan and issue bodies self-contained because `/tmp` is ephemeral.
