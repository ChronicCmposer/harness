# Defect Log — Magic Context Functional Report & Map

Produced by the self-review in `REPORT.md` §6. Severity definitions used:

- **Critical** — would make the report/map misleading or wrong about core behaviour.
- **High** — materially incomplete/misleading core explanation, or a real
  functional risk.
- **Medium** — accuracy/coverage gap that does not change the main story.
- **Low** — cosmetic/wording/minor.

Two tables are given: defects in *this deliverable* (D-*) and defects/risks in
*the plugin’s functional design* found while reading (F-*). The plugin rows are
observations, not requests to change the deliverable.

---

## A. Report / concept-map defects (self-review)

| ID | Severity | Category | Description | Evidence | Remediation / fix | Status |
|---|---|---|---|---|---|---|
| D-01 | High | Evidence provenance | Core runtime TypeScript is not shipped; behaviour had to be reconstructed from bundled `dist` JS plus `.d.ts`. If not disclosed, cited “line numbers” look like upstream source and may not survive a rebuild. | `src/` contains only `shared/`, `config/`, `agents/`, `dreamer/`, `tui/`, `v2/tui`; no `src/index.ts`, `src/hooks/`, `src/features/magic-context/{transform,compartment,memory,search}`. | Disclosed in REPORT §1 “Evidence provenance” and in every defect note; references clearly name `dist/`. | Mitigated |
| D-02 | Medium | Accuracy — v2 facts | First draft repeated the README’s `<facts>` language and could imply session facts are injected. In v2 the renderer never emits `<session_facts>`; facts are promoted to `memories` and rendered via `<project-memory>`. | `dist/hooks/magic-context/decay-render.d.ts` (“v2 faithful facts: … NEVER emits a `<session_facts>` block”); `renderM0` (`dist/index-ncpz4s1k.js:11750`) has no facts section. | REPORT 3.5 and MAP 3.3 now say facts are promoted to memory; no facts block is claimed. | Fixed |
| D-03 | Medium | Accuracy — blocking claim | “Never blocks the primary” was too absolute: a pass can await a bounded historian join under force/emergency. | `compartmentPhase.awaitedCompartmentRun` / `justAwaitedPublication` in `createTransform` (`dist/index-ama2fw61.js:26392-26399`); `ActiveCompartmentRun.promise` in `compartment-runner.d.ts`. | Wording changed to “does not block a *normal* pass”; map step 7 says “if a run was just awaited, adopt its publication”. | Fixed |
| D-04 | Medium | Coverage — 80/20 | Auto-search (on by default, runs each turn and appends a hint) was initially omitted from the core set, understating what the user experiences every turn. | README “Auto search hints (on by default)”; `auto-search-hint.d.ts`; `buildAutoSearchHint`; postprocess wiring `dist/index-ama2fw61.js:26706+`. | Folded into 3.5 (durable memory / recall) rather than counted as a sixth mechanism; noted in RISK/§5 that it is on by default. | Fixed |
| D-05 | Medium | Accuracy — cache TTL | Draft implied an expired provider cache would fold `m[0]`. The code records `cacheExpired` but explicitly does not fold on it. | `M0HardSignals.cacheExpired` doc comment in `inject-compartments.d.ts`: recorded for logs only, “an expired cache never triggers a fold”; `computeHardCacheExpired` `dist/index-67427f4f.js:766`. | REPORT 3.1 lists only marker/hard changes as fold triggers; map panel (c) lists the true triggers. | Fixed |
| D-06 | Low | Map layout | First three-box draft concatenated pre-padded strings, double-counted offsets, produced 142-column lines and misaligned borders; abbreviations were also not all defined. | Self-check output: `OVER 45 142 … OVER 49 142`; visual review of the first panel (a). | Rebuilt panel (a) on a fixed-width canvas; added the legend; re-measured every line with Python `unicodedata.east_asian_width`. Max now 82 ≤ 140. | Fixed |
| D-07 | Low | Wording — trigger band | Draft said “force band 85%” unconditionally. Actual force band is `max(85, threshold+2)`, so it changes with the configured execute threshold. | `src/shared/escalation-bands.ts`: `forceMaterializationPercentage: Math.max(85, threshold + 2)`. | REPORT 3.2 and map write `max(85, threshold+2)` / “default 85%”. | Fixed |
| D-08 | Low | Wording — tool count | “Five `ctx_*` tools” is accurate for normal sessions, but dreamer-only surfaces add `ctx_memory_curate` and `ctx_memory_list`. | `createDreamerMemoryTools` (`dist/index-ama2fw61.js:29559+`); `DREAMER_ONLY_MEMORY_TOOL_NAMES`. | REPORT clarifies “five primary tools (and dreamer-only memory tools)”. | Fixed |
| D-09 | Low | Evidence — chunk attribution | Draft attributed `runPostTransformPhase2` to the same chunk as `createTransform`; it is defined in `dist/index-67427f4f.js`, not `dist/index-ama2fw61.js`. | `grep -n 'async function runPostTransformPhase2' dist/index-67427f4f.js` → `7499`. | REPORT §4 and appendix corrected; map’s panel (d) unaffected (it did not name that symbol). | Fixed |
| D-10 | Low | Evidence — non-shipped source paths | Map panel (d) and REPORT §3.3 cited `src/index.ts` and `decay-curve.ts` as if shipped. Neither exists under `src/`; the actual shipped references are `dist/index.js` and `dist/hooks/magic-context/decay-curve.d.ts` (+ `decay-render.d.ts`). | `find src -name index.ts` (none); `ls src/hooks/magic-context/decay-curve.ts` (missing); shipped files exist at `dist/index.js:12969` and `dist/hooks/magic-context/decay-curve.d.ts`. | Panel (d) now names `dist/index.js:12969`/`:12398` and marks upstream `src/index.ts` as NOT shipped; decay row names the two `dist/hooks/magic-context/*.d.ts` files; REPORT §3.3 names the shipped `.d.ts`. | Fixed |

Self-review counts: **Critical 0 · High 1 · Medium 4 · Low 5 · Total 10.**

---

## B. Plugin functional-design risks observed (not defects in the deliverable)

These are real behavioural risks or sharp edges in the plugin as built. They are
not counted in the report/map defect counts above.

| ID | Severity | Category | Description | Evidence | Suggested fix / mitigation | Status |
|---|---|---|---|---|---|---|
| F-01 | High | Availability — emergency fail-closed | If the window is over the hard limit and the protected tail leaves no eligible head to summarise (e.g. one giant in-progress block), the transform can refuse the request with “Context full — /ctx-flush or /clear to continue.” rather than serving it. | `EMERGENCY_REFUSAL_NOTICE` in `transform.d.ts`; `hostRefuse` / `abortSessionFailClosed` usage in `createTransform` (`dist/index-ama2fw61.js:27092-27100`); map’s `RECOVERY_NO_HEAD_LIMIT` path. | Add an automatic fallback that trims the largest eligible block or spills to a fresh synthetic summary instead of refusing; surface a clear recovery action. | Verified, by design |
| F-02 | Medium | Configuration — missing historian | `historian.opencode.model` is required. With no real `provider/model`, the plugin loads but historian runs fail, older history is never summarised, and repeated failure notices appear. | README “Required: historian.opencode.model”; `historianRunnable` gates `canRunCompartments` (`dist/index-ama2fw61.js:25633`). | Validate at boot and either disable mutation with one clear banner or fall back to a cheap default model; document the exact failure text. | Verified |
| F-03 | Medium | Coexistence — conflict self-disable | Magic Context disables itself when native compaction or another context manager is active. A user who installs it without removing `opencode-dcp`/OMO hooks gets an inert plugin and may lose history management. | README compatibility section; `detectConflicts` / `resolveCompactionForBoot` import in `dist/index.js:12398+`, `pluginConfig.enabled = false` on conflict (`dist/index.js:12494`). | Make `doctor` run automatically on first boot, or keep additive memory on while refusing only the compaction path. | Verified |
| F-04 | Medium | Data durability — shared SQLite | All memory/history lives in one `context.db`. A mixed-version process set blocks migrations; an ephemeral DB silently loses all memory. | README Storage section; `enforceSchemaFence` / `LATEST_SUPPORTED_VERSION=95` in `storage-db.d.ts`. | Ship an explicit “storage not persisted” health check; back up on migration; document volume mount for containers. | Verified |
| F-05 | Low | Maintenance — compiled TUI drift | `src/tui-compiled` is checked-in build output; drift is caught only by `check:tui-compiled`. Presentation-only. | `package.json` scripts `build:tui`, `check:tui-compiled`; `src/tui-compiled/*`. | Generate in CI; do not hand-edit. | Verified |

Functional counts: **Critical 0 · High 1 · Medium 3 · Low 1 · Total 5.**

---

## C. Severity totals (all rows)

| Severity | Report/map | Plugin risks | Grand total |
|---|---:|---:|---:|
| Critical | 0 | 0 | **0** |
| High | 1 | 1 | **2** |
| Medium | 4 | 3 | **7** |
| Low | 5 | 1 | **6** |
| **Total** | **10** | **5** | **15** |

No item is marked “Needs verification”: every row was checked against a concrete
file/symbol during self-review. The only residual uncertainty is the exact
upstream-source line number, which is impossible to provide because that source
is not shipped (D-01).
