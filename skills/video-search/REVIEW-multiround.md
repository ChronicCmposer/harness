# Adversarial review — multi-round video-search (SKILL.md §3.2, QUERY_DESIGN.md §7)

Scope: `SKILL.md` lines 3, 85–87, 410–647; `QUERY_DESIGN.md` lines 189–202; referenced scripts
(`yt_find.py`, `yt_verify.py`, `yt_rank.py`, `common.py`, `browse.mjs`) and tests.
Method: offline inspection, live parse of `yt_rank.py`/`yt_find.py`/`common.py`, synthetic fixtures
for the two heredocs and the exit-4 path, and the full offline suites. No network/YouTube/Data API calls.

**Bottom line:** no outright Blocker (every CLI in the new section parses and runs), but there are
five Major defects: the final-union dedupe drops cross-round source provenance (silently weakening
the relevance gate), the reusable final commands hard-code the worked example's dates and `--top 5`,
the final canonical report is written with empty `sources`, the stopping rules are not decidable, and
the "top-N unchanged" stop compares ranks produced under different gates. The block is also very
expensive (3,425 tokens, 25% of `SKILL.md`) for logic that could be stated in roughly half the space.

---

## 1. Defect log

Severity: **Blocker** = command fails / invariant violated; **Major** = wrong result, material
ambiguity, or significant token waste; **Minor** = friction / partial ambiguity; **Nit** = wording.

| ID | Severity | Aspect | Location (file:line) | Defect | Evidence | Suggested fix | Confidence |
|---|---|---|---|---|---|---|---|
| MR-01 | **Major** | Correctness / safety | `SKILL.md:555-574` (esp. 569-573) | Final-union dedupe keeps the **first** record per ID and discards later rounds' `sources`, so an ID seen as `ytdlp` in round 1 and `web` in round 2 ends with `sources:["ytdlp"]`. That removes the `≥2 distinct sources` relevance bypass and under-reports provenance. | Dedupe outputs the raw first line (`print(line)`); `yt_verify.py:279` copies `record["sources"]` into `sources_by_id`; `yt_verify.py:556-569` writes those into the verified record; `yt_rank.py:236` uses `len(set(record["sources"])) >= 2` as a pass. Contrast `yt_find.py:91-99`, which explicitly unions sources on collision. Empirical: synthetic union retained `["ytdlp"]` only. | On collision, merge `sources` (and prefer a more precise `date_hint`) before printing, or reuse `yt_find.merge_candidate` semantics. | High |
| MR-02 | **Major** | Executability | `SKILL.md:577-586` | The generic final verify/rank block hard-codes the worked example's window (`2026-06-10`/`2026-12-10`) and `--top 5`. Copying it for any other topic/window/target verifies the wrong window and returns the wrong shortlist length. | §3.2.3 says "same … window"; §3.2.1 says target is parsed separately; the block still uses literals from §3.2.1/§3.2.6. Contract: `yt_verify` enforces `--after/--before` exactly. | Read `after`/`before`/`max_per_query` from `final-job.json` (e.g. `jq -r '.window.after'`) and use `--top "$TARGET"`; keep literals only in the worked example. | High |
| MR-03 | **Major** | Consistency / honesty | `SKILL.md:583-586`, `589-592`, `826-827` | The final rank omits `--sources` (and `--prefiltered`), so the canonical `report.json` gets `sources: []`, `report.md` prints "Sources - none", and `prefiltered` is empty — despite §7 requiring per-source status/note and honest gap reporting. The parenthetical "§7 already makes `sources` informational" misstates §7. | Live test: `yt_rank.py --in …--job final-job.json --top 5` returned `results=5, sources=[]`. `_read_sources` returns `[]` when the flag is absent (`yt_rank.py:119-121`). §7 `826-827` says the opposite. | Merge per-round `sources.json` into a union and pass it; either pass a union `prefiltered.jsonl` or explicitly label the report "sources omitted" and keep source gaps in a separate final section. Do not overwrite the canonical report with empty provenance silently. | High |
| MR-04 | **Minor** | Ambiguity | `SKILL.md:589-592` | "pass the last round's if its source availability is representative" conflates two flags: `--sources` is source availability; `--prefiltered` is window pre-filter evidence and a single last-round file cannot cover earlier rounds. | `yt_rank.py:34-35` takes one path each; `_read_prefiltered` reads exactly that file. | Give separate instructions for `--sources` (merge/union) and `--prefiltered` (omit or concatenate), and define "representative". | High |
| MR-05 | **Minor** | Cost / correctness claim | `SKILL.md:589`; cf. `259-260`, `yt_verify.py:30,349-372` | "already-fetched IDs are served from the 6 h cache" is only true for the **same fetcher origin** and **within 6 h**. The final verify does not pin `--fetcher`, so a resolved fetcher change (or a multi-round run >6 h) re-fetches everything and can change frozen views. | Cache is `(id, origin)` with `CACHE_TTL_SECONDS = 6*60*60` (`yt_verify.py:30,321-372`); final command has no `--fetcher`. | Pin the same `--fetcher` used in rounds (or document the caveat) and say "within 6 h and the same origin". | High |
| MR-06 | **Minor** | Quota | `SKILL.md:642-643` | "reserve a page of headroom per remaining round" is wrong: a round costs `Q` search calls (more with pages), so the reserve must be `Σ(queries × pages)` for remaining rounds, not one page. Contradicts the formula in the same paragraph. | §3.2.7 itself says a round costs `Q` calls; code `yt_find.py:362-409` issues one call per page per query. | "Reserve `Σ(Q_r × pages_r)` for remaining rounds, plus one retry per round." | High |
| MR-07 | **Major** | Ambiguity / decidability | `SKILL.md:602-618` | Stopping predicates are undefined: "effectively none", "< 2 new gate-passers compared with the prior round", and "your own plan's quality bar" have no machine or numeric definition; `plan.json` has no quality-bar field. Different agents will stop at different rounds. | §3.2.1 `plan.json` schema (`436-449`) has only topic/target/rounds/window/rounds[]; §3.2.5 invokes an undefined "quality bar". | Define one concrete rule (e.g. stop when a round yields 0 new gate-passers, or when the union top-N is identical for two rounds) and add any threshold to `plan.json`. | High |
| MR-08 | **Major** | Correctness of stopping | `SKILL.md:608`, cf. `469-470`, `583-586` | "the top-N list is unchanged across two consecutive rounds" compares **round-local** reports ranked against **different** `job.json` query sets (hence different relevance gates), not a stable union. An "unchanged" list can reflect gate changes rather than saturation; a changed list can reflect vocabulary drift. | §3.2.2 ranks with the round's job; §3.2.3 builds the union only at the end. `yt_rank._job_terms` derives terms from the current job (`yt_rank.py:190-197`). | Re-rank each round against the running union (or compare `new_unique_ids`/gate-passers per round) before applying the "unchanged" stop. | High |
| MR-09 | **Minor** | Executability / resumability | `SKILL.md:472-474`, cf. `138-139` | A dead round (`yt_find` exit 4) leaves an empty `candidates.jsonl.tmp` and no `candidates.jsonl`; the §2.4 `… > tmp && mv` idiom silently skips the `mv`, and "repeat §2.2–§2.6 verbatim" gives no explicit exit-4 branch. A `set -e` driver aborts. | Synthetic run: exit 4, `candidates.jsonl.tmp` 0 bytes, no `candidates.jsonl`. `yt_find.py:930` returns `EXIT_TOTAL_SOURCE_FAILURE`. | Show a minimal `if yt_find …; then mv …; elif [ $? -eq 4 ]; then rm -f tmp; record dead round; else exit; fi` and state that `./round-*/candidates.jsonl` is then absent. | High |
| MR-10 | **Minor** | Ambiguity | `SKILL.md:420-431` | Round parsing is self-contradictory: the table maps vague iterative wording to **3**, but the fallback says "if still ambiguous, use 2"; "at least 4 rounds" is capped at 5 while the same paragraph says never exceed 5 without confirmation. | Table rows `423-426` vs fallback `430-431`. | State a single precedence order (explicit integer → explicit "at least" → 3 for any iterative language → 1) and drop the "use 2" fallback. | High |
| MR-11 | **Minor** | Wording / schema | `SKILL.md:478-480` | Calls the footer entries "counts", but `filtered_irrelevant` (and the other buckets) are lists of objects; only `below_top` is an integer. The text later corrects this, but the first instruction is wrong. | `yt_rank.py:163-178`, `FOOTER_KEYS` at 24-25; sample report: `filtered_irrelevant` list of 122, `below_top` int 612. | Say "footer buckets (lists) and the `below_top` count". | High |
| MR-12 | **Minor** | Maintainability / drift | `SKILL.md:432-449` | `plan.json` is free-form prose with no schema, validator, or append command; scripts ignore it (confirmed no references in `scripts/` or `tests/`). `source_gaps`/`gate_passed` can silently drift or be omitted, and the final write-up depends on it. | `grep` for `plan.json` in scripts/tests: none; only `SKILL.md` mentions it. | Add a tiny append snippet or JSON schema, and require `plan.json` to be validated by a test/lint. | High |
| MR-13 | **Minor** | Ambiguity / drift | `SKILL.md:539-547` | `final-job.json` is described only in prose; there is no command, and the union must be case-insensitively deduped in round order with the same window/max_per_query. Easy to omit a lane or copy a stale window. | No creation command; `common.parse_job` rejects unknown keys but cannot detect a missing lane. | Provide a `jq`/Python snippet that reads `plan.json` (or round `job.json`s) and emits `final-job.json`. | High |
| MR-14 | **Nit** | Consistency | `SKILL.md:541-544` | "The relevance gate is computed from `topic` + the job's queries" omits the exact-topic substring and `≥2 sources` bypasses, so agents may over-estimate the value of adding lanes. | `yt_rank.py:230-236` has three pass conditions. | Mention all three, or say "primarily from". | High |
| MR-15 | **Nit** | Docs / maintainability | `README.md:40`; `README.md:34-68`, `125-145` | `README.md` is not updated for multi-round: the file map describes `QUERY_DESIGN.md` without refinement, and Quick start/architecture remain one-shot. No test references `round`, `plan.json`, or the heredocs. | `grep -n "round\|multi" README.md` returns no feature mention; tests have no round fixtures. | Add a one-line README pointer and at least a regression test for MR-01/MR-09 heredoc/exit-4 behavior. | High |
| MR-16 | **Minor** | Consistency | `SKILL.md:609-611` | Refers to a "`quotaExceeded`/`dailyLimitExceeded` event", but the emitted events are `dataapi_quota`/`dataapi_retry`; terminal quota is a loud stderr line plus `ErrorRecord`s, not an event with that name. | `SKILL.md:308-322`; `dataapi.py:26-30`; `yt_find.py` terminal-quota path. | Say "a terminal `quotaExceeded`/`dailyLimitExceeded` reason/warning". | High |
| MR-17 | **Nit** | Executability wording | `SKILL.md:463-468` | "repeat §2.2–§2.6 verbatim" conflicts with the deviations: §2.2 uses `$RUN/steps-1.json`, §2.5 uses the §2.1 example dates, and `$RD/steps-<q>.json` leaves `<q>` (index? slug?) undefined. | §2.2 `95`, §2.5 `157`; deviations at `466-468`. | Say "use the §2.2–§2.6 templates with `$RD` and this run's dates"; define `<q>` as the 1-based query index. | High |
| MR-18 | **Nit** | Token / duplication | `QUERY_DESIGN.md:189-202` | §7 is almost a compressed copy of `SKILL.md:410-647`; it adds little beyond the pointer and repeats the bucket/`sources.json` guidance. | Measured 261 tokens; most sentences restate §3.2.2/§3.2.3. | Cut to 4–6 lines: state the loop, point to §3.2, and keep only the QUERY_DESIGN-specific tokenization caveat. | High |

No **Blocker** was found: `--prefiltered`/`--sources` are optional (`yt_rank.py:34-35`), `--top`/`--min-term-hits`/`--format` exist (`36-41`), `yt_find` exit 4 is real (`common.py:17`, `yt_find.py:930`), candidate records use `id` (not `videoId`), `parse_job` rejects `rounds`, and all scripts ignore `plan.json`.

---

## 2. Failure-mode matrix

| Scenario | Covered? | Where | Residual risk |
|---|---|---|---|
| Dead round (`yt_find` exit 4) | **partial** | `SKILL.md:472-474` | No exit-4 branch for the `&& mv` idiom; empty `.tmp`, no candidates; `set -e` aborts (MR-09). |
| Partial/failed sources | **yes** | `SKILL.md:508-511`, `612-613`; §7 `826-827` | Final report omits `sources` entirely, so the "honest gaps" instruction has no data in the canonical report (MR-03). |
| Cache staleness / wrong-origin hit | **partial** | `SKILL.md:533-537`, `589-592`; `yt_verify.py:30,349-372` | `(id, origin)` key + 6 h TTL is stated, but the 6 h expiry and fetcher-change risk are not; final verify does not pin the fetcher (MR-05). |
| Dedupe collisions | **partial** | `SKILL.md:533-537`, `555-574` | Dedupes by ID correctly, but discards later `sources`/`date_hint`; weakens the 2-source gate and provenance (MR-01). |
| Union-job gate widening | **partial** | `SKILL.md:544-547` | Warns about >10–12 queries, but the final union still adds every query; no check that a lane actually contributed gate-passers; precision can silently fall. |
| `plan.json` drift / omission | **no** | `SKILL.md:432-449` | Free-form, no validator, no append command, ignored by scripts; source gaps and refinement trail can be lost (MR-12). |
| Resumability across rounds | **partial** | `SKILL.md:463-465` | `.tmp`+`mv` per phase and per-round dirs help, but there is no round-completion marker; a crash mid-round is ambiguous, and `plan.rounds` is manual. |
| Non-English titles | **partial** | `SKILL.md:856-860`; `QUERY_DESIGN.md:155-158` | Correctly warned, but §3.2's "dead lane = all `filtered_irrelevant` with `term_hits:0` and unrelated titles" can mislabel a strong non-English lane if the agent does not hand-check. |
| Fiction / homonym false positives | **yes** | `SKILL.md:394-408`, `861-864`; §3.2.2 step 4 | Still agent judgment; the "precision signal" is qualitative. |
| Quota exhaustion mid-round | **partial** | `SKILL.md:609-611`, `634-646`; §2.8 `318-322` | No way to read remaining quota before a round; terminal quota stops only the Data API path, other sources continue, and the "event" naming is inaccurate (MR-16). |
| Bot-checks / repeated 429 | **partial** | `SKILL.md:645-646`, `699-723` | Guidance is qualitative ("widen", "slow down"); no per-round retry budget or hard stop. |
| Empty final results | **partial** | `SKILL.md:594-600`, `617-618` | "only M of N qualify" implies M may be 0, but there is no explicit "report zero results, do not invent/pad" branch for the all-empty case. |
| Contradictory user wording | **partial** | `SKILL.md:420-431` | Precedence is stated but the 2-vs-3 fallback and the "at least 4"/cap interaction remain contradictory (MR-10). |
| <3 viable queries after refinement | **partial** | `SKILL.md:459-461` | Says "merge two lanes rather than repeating one"; no rule if the merge still yields <3, and duplicate-query rejection is enforced by `parse_job`. |
| Choosing `--top` during review | **yes** | `SKILL.md:469-470` | `max(target, 10)` is explicit; the final `--top 5` is the hard-coded problem (MR-02). |

---

## 3. Token assessment

Independent measurements with the DeepSeek tokenizer reconcile **exactly** with the supplied baselines:

| Artifact | Tokens | Lines | Words | Share |
|---|---:|---:|---:|---:|
| `SKILL.md` (whole) | **13,569** | 941 | 6,504 | 100% |
| `SKILL.md` §3.2 (410–647) | **3,425** | 238 | 1,691 | **25.2% of SKILL.md** |
| `QUERY_DESIGN.md` (whole) | **2,801** | 202 | 1,645 | — |
| `QUERY_DESIGN.md` §7 (189–202) | **261** | 14 | 154 | 9.3% of QD |
| **Added total** | **3,686** | 252 | 1,845 | ~22.5% of the two docs |

Sub-block token counts (for compression targets):

| Sub-block | Tokens |
|---|---:|
| §3.2.1 parsing + plan | 388 |
| §3.2.2 per-round loop | **1,401** |
| §3.2.3 final union job | ~150 |
| §3.2.4 final top-N | **630** |
| §3.2.5 stopping | ~280 |
| §3.2.6 worked example | 251 |
| §3.2.7 quota | 251 |

**What the delta buys:** a repeatable loop (plan → discover → review → refine), a durable refinement
trail, stopping rules, and quota accounting. That is worth maybe **1,200–1,600 tokens**. The block is
roughly **2× that**, largely because it reprints pipeline commands and restates §2.8/§3/§7.

**Redundancy list**

1. **§3.2.7** (251 tok) restates §2.8 quota (`281-306`) and §3 (`390-392`).
2. **§3.2.4** (630 tok) reprints §2.5/§2.6 command templates almost verbatim.
3. **§3.2.2** (1,401 tok) re-explains bucket inspection already in §7/§7.1 and repeats the §2.1
   "≥3 distinct queries" rule.
4. **§3.2.6** (251 tok) is a prose replay of §3.2.2/§3.2.4.
5. **§3.2.1** (388 tok) includes a parsing table that could be 4 lines.
6. **QUERY_DESIGN §7** (261 tok) duplicates §3.2.2/§3.2.3.
7. **§3.2.5** (280 tok) spends most of its words on undefined thresholds.

**Concrete compression opportunities (rough savings)**

- Collapse §3.2.7 to two sentences pointing at §2.8: **~180 tokens**.
- Replace §3.2.4's verify/rank boilerplate with "same as §2.5/§2.6, using `final-job.json` and
  `--top "$TARGET"`", keeping only the dedupe heredoc: **~280 tokens**.
- Trim §3.2.2 review prose and let §7/§7.1 own the bucket semantics; keep only multi-round deltas:
  **~450 tokens**.
- Reduce §3.2.6 to four bullets (or move it to QUERY_DESIGN): **~150 tokens**.
- Compress §3.2.1's table and plan example: **~170 tokens**.
- Replace §3.2.5's vague predicates with one concrete rule: **~100 tokens**.
- Cut QUERY_DESIGN §7 to a 4–6 line pointer: **~140 tokens**.

Total realistic saving: **~1,300–1,500 tokens** (~38–44% of the added block; ~10% of `SKILL.md`).
A conservative edit still saves **~900**.

---

## 4. Validation evidence

- **Python suite:** `python3 -m unittest discover tests` → **297 tests, OK (skipped=2)** in
  7.5 s. Stderr contained expected Data API fallback / token-permission warnings; not new defects.
- **Node suite:** `node --test 'tests/*.mjs'` → **12 pass, 0 fail**.
- **§3.2.4 dedupe heredoc:** synthetic `round-01`/`round-02` with a duplicate ID, invalid JSON, and a
  blank line → produced 4 unique IDs, exit 0. It **works for ID dedupe** but retained only the first
  record's `sources` (MR-01).
- **§3.2.2 `filtered_irrelevant` join heredoc:** synthetic `report.json` + `verified.jsonl` → printed
  the two filtered IDs with title/channel/description, exit 0. Field name is `id`; `description` may be
  `null` and is handled.
- **`yt_rank` CLI:** `--prefiltered` and `--sources` are **optional**; `--top`, `--min-term-hits`,
  `--format` exist (`yt_rank.py:32-43`). The §3.2.4 rank command (without `--prefiltered`/`--sources`)
  runs, returning `results=5, sources=[], footer.prefiltered=[]` (MR-03).
- **Wide re-rank:** `--top 200 --format md` on a real `verified.jsonl` succeeded without fetching.
- **`yt_find` exit 4:** with all sources disabled/empty, exit code **4**, empty `candidates.jsonl.tmp`,
  no `candidates.jsonl` (MR-09). `common.EXIT_TOTAL_SOURCE_FAILURE = 4` (`common.py:17`).
- **`parse_job`:** `rounds` is rejected as an unknown key (`common.py:111-117`), matching §2.1.
- **`plan.json`:** no references anywhere in `scripts/` or `tests/`; truly ignored.
- **Sample report:** `${XDG_CACHE_HOME:-/cache}/video-search/.../report.json` shows `footer.filtered_irrelevant` is a list of
  `{id, term_hits}` and `below_top` is an integer, confirming the heredoc assumptions and the §3.2.2
  wording issue.
- **Code coverage of the feature:** no test or README section references rounds/`plan.json`/the
  heredocs (MR-15).

---

## 5. Verdict

**Revise.**

The section is executable and concept-correct, but it is not safe to ship as-is: the union dedupe can
silently narrow the relevance gate (MR-01), the reusable final commands can verify the wrong window and
return the wrong N (MR-02), and the canonical final report loses source provenance (MR-03). The
stopping rules are not decidable (MR-07/MR-08), and the block costs 25% of `SKILL.md` for roughly half
that in unique value.

**Top 3 fixes by leverage**

1. **Merge `sources` (and prefer the best `date_hint`) in the final-union dedupe** — a few lines of
   Python; restores the 2-source gate and provenance. Then pin the same fetcher (or document the cache
   caveat).
2. **Parameterize the final verify/rank block** — read the window and target from `final-job.json`,
   pass a merged `sources.json`, and never emit a canonical report with `sources: []`.
3. **Rewrite §3.2.5 around one concrete, union-based stop rule and compress §3.2.1/§3.2.6/§3.2.7 +
   QUERY_DESIGN §7** — removes 900–1,500 wasted tokens and the largest decidability gaps.
