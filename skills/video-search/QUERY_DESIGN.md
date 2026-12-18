# Query design for date-windowed video search

`job.json` needs **at least 3 distinct `queries`** (`common.parse_job`). This document
explains how to choose them well. The short version: queries are not just search
strings — they are also the vocabulary of the relevance gate — so a careless fan-out
either starves the gate (drops good videos) or floods it (admits noise). The lane
method below maximizes recall across semantic sub-clusters while keeping the term
set discriminating.

## 1. The dual-use contract

Every query does two jobs at once:

1. **Retrieval.** It is sent verbatim to yt-dlp search, the YouTube results page
   (`search_query`), and the Data API `search.list`. More varied queries reach more
   of the result space.
2. **Relevance vocabulary.** `yt_rank._job_terms()` runs `common.extract_terms()`
   over `topic` and then every query, in order, and unions the tokens. A verified
   video passes the gate when **any** of these is true (`_passes_relevance`):
   - it matches at least `--min-term-hits` distinct job terms (default **2**), where
     `_term_hits` counts the intersection against **title + description only**;
   - its title+description contains the exact `topic` string, lowercased;
   - it was seen by at least **2 distinct discovery sources**.

`common.extract_terms()` is literal, not semantic: it lowercases, splits on
anything outside `[a-z0-9+#.]`, drops tokens shorter than 2 chars and `STOPWORDS`,
strips trailing dots, and folds a trailing `s` (when length >= 4 and not `ss`).
Consequences you must design around:

- Hyphens split: `legacy-code` becomes `legacy`, `code` — not one token.
- A trailing `s` folds for any word of length ≥ 4 that does not end in `ss`, whether
  or not it is a plural: `personalities` becomes `personalitie` (not `personality`)
  and `crisis` becomes `crisi`.
- Punctuation is not a ranking trick; write plain multiword phrases.
- Filler (`best`, `guide`, `tutorial`, `explained`, a bare `2026`) becomes gate
  vocabulary that admits off-topic matches without adding *discriminating* signal.

## 2. Why the naive fan-out fails (measured)

Two full runs, same topic (`psychology and identity stories`), same window
(`2026-11-15`..`2026-11-29`), same `max_per_query` (20), same page/web/verify/rank
stages. Only the query set differed.

| metric | design (7 lane queries) | control (3 paraphrases) |
|---|---|---|
| candidates discovered | 383 | 172 |
| verified | 369 | 164 |
| passed relevance gate | 84 | 38 |
| `filtered_irrelevant` | 34 | 19 |
| verified-set overlap | 67 shared; **302 design-only**; 97 control-only |
| top-10 overlap | **2 of 10** | |
| best-ranked view counts | 84k / 171k / 53k / 33k | 33k / 31k / 26k / 18k |

The control was the literal topic plus two obvious paraphrases. It **never
discovered** the two highest-view relevant videos, and it **filtered** a 53k-view
video essay that is squarely on-topic (`term_hits: 1`) because its subject word
(`self`) was absent from the thin query vocabulary. That is **gate starvation**: the
gate can only admit words the queries put into the term set.

The control's narrower vocabulary is also stricter — it admitted fewer fiction
false positives — so this is a recall/precision tradeoff, not a free win. Section 4
covers the guard.

## 3. The prompt

Use this verbatim (fill in the topic/window), or follow its rules manually.

```markdown
# Query design for date-windowed video search

Given a topic request and an absolute date window, produce the `topic` and 5-8
`queries` for a video-search job. Output ONLY a lane table and the final JSON.

## The one rule that governs everything
Queries are dual-use. Each is (a) a literal search string for YouTube search, the
results page, and the Data API `search.list`, AND (b) part of the relevance
vocabulary. The ranker tokenizes `topic` + every query (lowercased; hyphens split;
trailing -s folded (any word, len>=4, not -ss); stopwords dropped) and keeps a video only if it shares >=2
distinct terms (on title+description), OR contains the exact `topic` phrase, OR
appears in >=2 sources. Therefore every content word must be a discriminating term.
Filler ("best", "guide", "tutorial", "2026", "video", "explained") weakens the gate
— keep it out of `queries`.

## How to choose queries
Treat the topic as a point in embedding space and choose queries as landmarks in its
neighborhood by maximal marginal relevance: each must be maximally similar to the
topic and minimally similar to the queries already chosen. One query per semantic
sub-cluster — never N paraphrases of the same centroid. Cover these lanes (skip a
lane only if it is genuinely empty for the topic):

| lane     | what it is                                                          | example (topic: AI code migration)  |
| -------- | ------------------------------------------------------------------- | ----------------------------------- |
| anchor   | the exact topic phrase                                              | "AI legacy code migration"          |
| insider  | the jargon practitioners type, not the user's lay wording          | "LLM code modernization"            |
| entities | real named tools / libraries / people / orgs / benchmarks           | "OpenRewrite AI refactoring"        |
| build    | how-to / implementation register                                    | "migrating codebase with LLM"       |
| assess   | benchmark / release / comparison / post-mortem register            | "LLM refactoring benchmark results" |
| edge     | adjacent or contrarian concept a good result would still match      | "static analysis vs AI migration"   |

## Query shape
- 2-4 words, all high-IDF. No punctuation tricks.
- Prefer rare over common: common words land in YouTube's generic centroid; one rare
  entity word pins the right neighborhood.
- Remember tokenization: write "LLM legacy code migration", not "LLM-based
  legacy-code migration" (the hyphen splits and "based" is filler).

## Make `topic` do extra work
The exact-`topic` phrase bypasses the term gate, so `topic` must be the canonical
phrasing a genuinely on-topic video would contain verbatim — not the user's casual
wording. Make it the same as the `anchor` query.

## Cost
When Data API discovery is enabled, each query costs >=1 `search.list` call (daily
budget 100) and adds candidate noise. Stop at 5-8; add a query only if it opens a
new sub-cluster. Use `max_per_query` 10-20 for broad topics.

## Output
First the lane table, then clean JSON (no `_lanes` key — unknown keys are rejected):

{
  "topic": "<canonical phrase>",
  "queries": ["<anchor>", "<insider>", "<entities>", "<build>", "<assess>", "<edge>"],
  "window": {"after": "<YYYY-MM-DD>", "before": "<YYYY-MM-DD>"},
  "max_per_query": 20
}

Then one web-step query per 2-3 lanes: site:youtube.com/watch <query> after:<window.after>
```

## 4. Precision guard (story-like topics)

A broad lane set raises recall **and** admits false positives. Topics phrased as
"stories", "cases", or "documentaries" are the worst offenders: serialized fiction
dramas and animated listicles share words like `identity` / `story` / `psychology`
and can pass a two-term gate. After ranking:

- Review `results` titles for fiction markers (`drama`, `full movie`, `ENG SUB`,
  episode numbers) and veto the offending channel names in
  `channel-suggestions.txt` before merging (SKILL.md §2.7).
- If precision is poor, re-rank with `--min-term-hits 3` — cheap: re-ranking re-reads
  `verified.jsonl` and performs no fetching. Expect it to drop legitimate video
  essays too; compare both reports rather than trusting either blindly.
- Do **not** solve this by adding broad words (`story`, `drama`) to `queries`; that
  enlarges the gate and makes it worse.

## 5. Known failure modes

- **Gate starvation** — thin/paraphrase-only queries drop on-topic videos whose
  vocabulary never entered the term set. Symptom: `filtered_irrelevant` entries with
  `term_hits: 1` that are obviously relevant. Fix: add the missing lane/synonym and
  re-discover; or `--min-term-hits 1` for a one-off inspection.
- **Broad-gate false positives** — fiction, listicles, and unrelated "identity"
  (cybersecurity, games, politics) pass because two generic terms co-occur. Fix:
  §4 guard; prefer rare entity terms over generic ones.
- **Non-English blind spot** — `_term_hits` tokenizes English-style ASCII only, so a
  strong non-English video usually lands in `filtered_irrelevant` with
  `term_hits: 0` (measured: a 112k-view Chinese-language identity story). Rescue it
  by reading the bucket and hand-verifying; never fabricate English metadata.
- **Trailing-`s` fold trap** — `personalities` folds to `personalitie`, so it will not
  match a query term `personality`. If that distinction matters, include the exact
  surface form the title uses.
- **Source monoculture** — in the measured run all four best picks were discovered
  only by the web step. Keep the web step (mandatory) and vary its queries; do not
  treat yt-dlp or the Data API as sufficient alone.

## 6. Worked example

Topic `psychology and identity stories`, window 2026-11-15..2026-11-29:

| lane | query |
|---|---|
| anchor | psychology identity stories |
| insider | identity crisis psychology |
| insider | sense of self psychology |
| entities | dissociative identity disorder |
| assess | psychology documentary |
| edge | memory and identity |
| build | personality and identity |

Term set produced: `psychology, identity, storie, crisi, sense, self, dissociative,
disorder, documentary, memory, personality` (plus duplicates folded). `sense`/`self`
and `dissociative`/`disorder` were the terms that admitted the best video essays and
the DID documentary respectively. `documentary` widened recall and also admitted a
few documentary-adjacent misses — a candidate for pruning on a narrower topic.

The lane method is a heuristic, not a guarantee: verify with the §4 guard and the
report footers, and prune lanes that only add noise for your topic.

## 7. Multi-round refinement

For "3 rounds" / "refine based on what you find", re-plan the lane table between rounds
from evidence (results, footer buckets, `sources.json`) and rebuild the union job. The
full loop, dedupe, stopping rules, and quota math live in [`SKILL.md`](SKILL.md) §3.2.
Refinement changes the *query set*, not the tokenization contract in §1 — the trailing-
`s` fold and dual-use rule still apply to every new query.
