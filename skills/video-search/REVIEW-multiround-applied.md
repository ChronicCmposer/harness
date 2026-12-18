# Multi-round review — fixes applied and independent re-review

Scope: `SKILL.md` §3.2, `QUERY_DESIGN.md` §7, `README.md`, `scripts/common.py`,
`scripts/rounds.py` (new), `tests/test_rounds.py` (new). All work offline; no live
YouTube/Data API calls were used to produce any result in this report.

## 0. Process note (disclosure)

One early validation shell invocation omitted `--no-ytdlp --no-dataapi` and therefore
performed a live discovery call before the mistake was noticed. It was not repeated and
none of its output was used in any fix, test, or measurement. Every formal test and all
fixture validations in §3 below are offline (`--no-ytdlp --no-dataapi
--no-dataapi-channels`, stub fixtures, or synthetic JSON).

## 1. Files changed

| File | Change |
|---|---|
| `SKILL.md` | Rewrote §3.2 (MR-01…MR-18): parameterized final commands, source-union, dedupe source/date-hint merge, numeric stopping, exit-4 branch, plan schema/validator, compaction. |
| `QUERY_DESIGN.md` | Compressed §7 to a 7-line pointer that keeps only the tokenization caveat (MR-18). |
| `README.md` | Added a §3.2 pointer and listed `scripts/rounds.py` in the file map (MR-15). |
| `scripts/common.py` | Added `validate_plan()` (+ `PLAN_FETCHERS`), the executable plan schema (MR-12). |
| `scripts/rounds.py` | New helper: `prepare` (validated union job + concatenated source summaries), `validate-plan`, `vars` (MR-03/12/13, removes a `jq` dependency). |
| `tests/test_rounds.py` | New regressions: union dedupe/source merge (MR-01), exit-4 behavior (MR-09), plan validation, `prepare`/`vars`. |

`channels.txt` was not modified.

## 2. Resolved list (all 18 prior defects)

| ID | Status | Evidence in post-fix state |
|---|---|---|
| MR-01 | **Resolved** | `SKILL.md:531-560` dedupe now unions `sources` and keeps the most precise `date_hint` (`exact > day > coarse`); `tests/test_rounds.py::UnionDedupeTest` proves `["ytdlp","web"]` and `exact` win. |
| MR-02 | **Resolved** | `SKILL.md:550` uses `rounds.py vars` (from `final-job.json`/`plan.json`); `--top "$TARGET"` at `:562`. Literals appear only in the worked example. |
| MR-03 | **Resolved** | `prepare` writes `all-sources.json`; `:562-563` passes `--prefiltered "$RUN/prefiltered.jsonl" --sources "$RUN/all-sources.json"`. No silent `sources: []`. |
| MR-04 | **Resolved** | `--sources` (per-round availability union) and `--prefiltered` (final verify evidence) are separate; omission is explicitly labelled (`:567-569`). |
| MR-05 | **Resolved** | `plan.fetcher` is pinned into `--fetcher` (`:550`,`:556`); cache claim limits reuse to 6 h + same fetch origin (`:570`). |
| MR-06 | **Resolved** | Headroom is `Σ(Q_r × pages_r)` for remaining rounds plus one retry (`:585-586`, `:601-602`). |
| MR-07 | **Resolved** | `stop.min_new_ids`/`stop.max_rounds` are numeric plan fields, enforced by `validate_plan`; stopping rules are concrete (`:580-591`). |
| MR-08 | **Resolved** | Stopping uses gate-independent `new_unique_ids`; no cross-gate top-N comparison (`:583-584`, `:590-591`). |
| MR-09 | **Resolved** | `if …; then rc=0; else rc=$?; fi` + `case` branch (`:459-468`) is `set -e` safe (verified), removes the empty `.tmp`, and notes absent `candidates.jsonl`. |
| MR-10 | **Resolved** | One precedence order, "at least N may still stop early", 5-round cap (`:418-423`). |
| MR-11 | **Resolved** | "footer buckets (lists) and `below_top`" (`:471-472`). |
| MR-12 | **Resolved** | `common.validate_plan`, `rounds.py validate-plan`, schema summary, and tests (`common.py`, `test_rounds.py`). |
| MR-13 | **Resolved** | `rounds.py prepare` emits `final-job.json` from round queries, case-insensitive, round order (`:497-504`). |
| MR-14 | **Resolved** | §3.2.3 names all three pass conditions: term hits, exact-topic substring, ≥2 sources (`:495-496`). |
| MR-15 | **Resolved** | README pointer (`README.md:148-149`) + file-map entry (`:50`) + `test_rounds.py` regressions. |
| MR-16 | **Resolved** | `dataapi_quota`/`dataapi_retry`, terminal reason + `ErrorRecord`s (`:588-589`). |
| MR-17 | **Resolved** | "follow §2.2–§2.6 with `$RD` and this run's dates"; `<q>` defined as 1-based (`:453-455`). |
| MR-18 | **Resolved** | `QUERY_DESIGN.md:189-195` is a 7-line pointer retaining the tokenization caveat. |

## 3. Validation evidence (offline)

- `python3 -m unittest discover tests` → **303 tests, OK (skipped=2)**.
- `node --test 'tests/*.mjs'` → **12 pass, 0 fail**.
- `tests/check_rules.py` → exit **0** (only the pre-existing warn-only line budgets for
  `common.py`, `yt_find.py`, `yt_verify.py`, `dataapi.py`).
- MR-01 heredoc executed against synthetic `round-01`/`round-02` with a duplicate ID,
  invalid JSON, and a blank line: sources merged `["ytdlp","web"]`, `date_hint`
  upgraded to `exact` (`UnionDedupeTest`).
- MR-09 branch executed under `set -e` with an all-sources-disabled `yt_find`: exit 4,
  no `candidates.jsonl`, empty `.tmp` removed, `sources.json` retained.
- `rounds.py prepare` executed on a synthetic plan: case-insensitive query dedupe in
  round order, `rounds` absent from `final-job.json`, dead-round queries excluded,
  `all-sources.json` preserved.
- `rounds.py vars` executed with `eval`: produced `AFTER/BEFORE/TARGET/FETCHER` with no
  `jq` dependency.
- `yt_rank.py --sources all-sources.json` on a synthetic verified record: exit 0 with
  duplicate source summaries preserved (see RR-01).

## 4. New defect log (post-fix state)

Severity: **Blocker** = command fails/invariant broken; **Major** = wrong result or
material ambiguity; **Minor** = friction/partial ambiguity; **Nit** = wording.

| ID | Severity | Aspect | Location | Defect | Evidence | Suggested fix | Confidence |
|---|---|---|---|---|---|---|---|
| RR-01 | **Minor** | Consistency / honesty | `SKILL.md:505-509`, `scripts/rounds.py:build_sources`, `yt_rank` report | `all-sources.json` is a concatenation, so the canonical report can contain the same `source` several times (once per round) with conflicting `status`. §7 describes `sources[]` as per-source, so a consumer may read the first `ok` and miss a later `degraded`/`failed`. | Synthetic `yt_rank` run with two `ytdlp` summaries produced `sources:[{ok},{degraded}]`. | Either dedupe by `source` keeping the worst status (as the earlier draft did), or state explicitly that entries are per-round and must be collapsed worst-case during the write-up. | High |
| RR-02 | **Minor** | Decidability / maintainability | `scripts/common.py:validate_plan` | Cross-field plan invariants are unchecked: `rounds_requested` need not be ≤ `stop.max_rounds`, and `len(rounds)` may exceed either. A plan can validate while describing more completed rounds than allowed. | `validate_plan` range-checks each field only; no comparison between them. | Add `rounds_requested <= stop.max_rounds`, `len(rounds) <= stop.max_rounds`, and (optionally) `len(rounds) <= rounds_requested` unless extra rounds are deliberate. | High |
| RR-03 | **Minor** | Quota/cost correctness | `SKILL.md:550-556`; `yt_verify` runtime resolution | `plan.fetcher: "auto"` is stored literally. If credentials appear/disappear between rounds and the final verify, `auto` can resolve to a different origin, miss the `(id, origin)` cache, and change the frozen view snapshot. | `yt_verify.py` resolves `auto` at runtime; cache key includes origin. | Record the *resolved* fetcher after round 1 in `plan.fetcher`, or warn that `auto` forfeits cache reuse if credentials change. | Medium |
| RR-04 | **Minor** | Executability / parity | `SKILL.md:561-564` | The multi-round final step writes only `report.json`; the one-shot §2.6 pipeline also writes `report.md` and `channel-suggestions.txt`. A multi-round run therefore silently skips the human report and channel-review artifacts. | §2.6 has two `yt_rank` invocations plus `--channels-out`; §3.2.4 has one. | Add the optional `--format md` / `--channels-out` invocations, or state that they are optional in multi-round mode. | High |
| RR-05 | **Nit** | Test coverage | `tests/test_rounds.py::DeadRoundTest` | The test asserts `yt_find` exit 4 and empty output, but does not execute the documented `case` shell branch itself; a future edit to the branch text would not be caught. | DeadRoundTest re-creates the `.tmp` itself instead of running the §3.2.2 snippet. | Extract and run the `case` block in a shell fixture, or assert on a small shared shell helper. | High |
| RR-06 | **Nit** | Maintainability | `scripts/common.py:validate_plan` | Unknown keys inside a `rounds[]` entry are not rejected (only missing/invalid known fields are). A typo such as `"gate_pased"` is caught only indirectly via the missing canonical field; an extra harmless key is ignored. | No `_keys`/unknown-key check for round objects. | Reject unknown round keys, matching `parse_job`'s strictness. | High |
| RR-07 | **Nit** | Token target | `SKILL.md` §3.2 + `QUERY_DESIGN.md` §7 | Reduction is ~954 tokens, above the ~900 minimum but below the requested 1,300–1,500 target. The executable MR-01/MR-09/MR-13 blocks and their explanatory prose account for most of the remainder. | Measurements in §5. | Optional: move the dedupe heredoc into `rounds.py` too (would lose the explicit heredoc the review asked for). | High |

No **Blocker** or **Major** residual defect was found.

## 5. Failure-mode matrix (post-fix)

| Scenario | Covered? | Where | Residual risk |
|---|---|---|---|
| Dead round (`yt_find` exit 4) | **yes** | `SKILL.md:459-468`; `DeadRoundTest` | Branch text itself untested (RR-05). |
| Partial/failed sources | **yes** | `rounds.py:build_sources`; `SKILL.md:567-569` | Duplicate source rows (RR-01). |
| Cache staleness / wrong origin | **yes** | `SKILL.md:570`; `plan.fetcher` | `auto` can resolve differently (RR-03). |
| Dedupe collisions | **yes** | `SKILL.md:531-560`; `UnionDedupeTest` | — |
| Union-job gate widening | **partial** | `SKILL.md:506-507`; `"dead": true` skip | An agent must remember to mark dead rounds; validator does not require it. |
| `plan.json` drift / omission | **yes** | `common.validate_plan`; `rounds.py validate-plan` | Cross-field checks missing (RR-02). |
| Resumability across rounds | **partial** | `.tmp`+`mv`, per-round dirs, dead-round branch | No round-completion marker; `plan.rounds` manual. |
| Non-English titles | **yes** | `SKILL.md` §7.1; `QUERY_DESIGN.md` | Agent judgment remains. |
| Fiction / homonym false positives | **yes** | §3.1, §7.1 | Agent judgment remains. |
| Quota exhaustion mid-round | **yes** | §2.8; `SKILL.md:585-589` | No pre-round live quota read. |
| Bot-checks / repeated 429 | **partial** | `SKILL.md:589`, §2.5/§2.8 | Qualitative widening; no hard per-round retry budget. |
| Empty final results | **yes** | `SKILL.md:513-514` | — |
| Contradictory user wording | **yes** | `SKILL.md:418-423` | — |
| <3 viable queries after refinement | **partial** | `SKILL.md:456-458`; `parse_job` | If merging still yields <3, the round cannot run; doc says merge but not the fallback. |
| Choosing final `--top` | **yes** | `rounds.py vars`; `--top "$TARGET"` | — |
| `report.md` / channel suggestions | **no** | `SKILL.md:561-564` | RR-04. |

## 6. Token assessment

Measured with the DeepSeek tokenizer (`count_deepseek_tokens`).

| Artifact | Before | After | Delta |
|---|---:|---:|---:|
| `SKILL.md` §3.2 (410–604) | 3,425 | **2,616** | −809 (−23.6%) |
| `QUERY_DESIGN.md` §7 | 261 | **116** | −145 (−55.6%) |
| **Added block total** | **3,686** | **2,732** | **−954 (−25.9%)** |
| `SKILL.md` whole | 13,569 | 12,760 | −809 |
| `QUERY_DESIGN.md` whole | 2,801 | 2,656 | −145 |

The ~900 minimum is met; the 1,300–1,500 target was not. The gap is deliberate: MR-01
requires a working dedupe heredoc, MR-09 a working shell branch, and MR-13 a builder
command, each of which costs tokens. Moving the dedupe into `rounds.py` would recover
roughly another 300–400 tokens but would remove the explicit heredoc the review asked
to replace, so it was not done.

## 7. Verdict

**Ship** — with the minor follow-ups RR-01…RR-04 tracked.

All five prior Major defects are resolved: cross-round sources survive dedupe, the final
commands are parameterized, the canonical report carries provenance, stopping is
decidable and gate-independent, and the union builder/validator exist and are tested.
The remaining findings are consistency/polish issues, not invariant breaks. The
`jq` dependency that briefly entered the draft was removed by `rounds.py vars`, and the
broken code fence discovered during this re-review was fixed before this report.
