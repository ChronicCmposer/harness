---
name: video-search
description: Use when finding YouTube videos on a topic, especially recent uploads within a date window (e.g. "last 2 weeks"), ranking by views or popularity, building curated video lists, or running an iterative multi-round search that refines query terms between rounds. Covers yt-dlp search, browser-driven YouTube date-filtered search, channel RSS, web-search bridging, verification, relevance filtering, and multi-round review. Use ONLY for video search/curation, not downloading.
---

# video-search

Find, verify, and rank YouTube videos published inside a date window. Discovery is
deliberately redundant (yt-dlp date-sorted search, the YouTube results page, channel
RSS, web search, and the YouTube Data API). Verification is authoritative: `videos.list`
is the authoritative source when the Data API fetcher is selected (the default once a
credential is configured); otherwise full `yt-dlp -J` metadata is (one fetcher per invocation, no parity claim —
see §2.8). Nothing is ever fabricated: unknown values become `null` in JSON and
`"unknown"` in human-facing text.

## 1. When to use / when not to use

Use this skill when the user asks to:

- find videos **about a topic**, especially "recent", "new", "this week/month",
  "last N days/weeks", "what came out since …";
- rank or shortlist videos by popularity/views/recency;
- build a curated video list or reading/watch list for a subject;
- survey known channels for recent uploads on a subject (RSS source);
- establish what was published in an explicit date window (e.g. for a digest);
- verify metadata reliably from datacenter/hosted IPs where YouTube bot-walls
  yt-dlp (Data API mode is the default when configured, §2.8).

Do **not** use it to download media, transcribe videos, fetch comments, or search
non-YouTube platforms. Downloading is a separate consumer of `report.json`; this
skill never downloads.

## 2. The pipeline, step by step

Run every command **from the skill root**:

```bash
cd /config/opencode/skills/video-search
```

All Python is `python3` (Python 3.10+; the container image provides 3.15). Each
phase writes `<name>.tmp` and is moved into place only on success, so a crashed
run resumes from the first missing file and re-verification is cheap (6 h SQLite
cache under `${XDG_CACHE_HOME:-/cache}/video-search`, default `/cache/video-search`).

### 2.0 Create the run directory

```bash
SKILL=/config/opencode/skills/video-search
RUN=${XDG_CACHE_HOME:-/cache}/video-search/runs/$(date -u +%Y%m%dT%H%M%SZ)-my-topic-slug
mkdir -p "$RUN"
```

`<topic-slug>` is lowercase, non-alphanumerics collapsed to `-`, trimmed, max 48
chars (`common.slugify`). The run directory holds `job.json`, `page-hits.txt`,
`web-hits.txt`, `candidates.jsonl`, `sources.json`, `prefiltered.jsonl`,
`verified.jsonl`, `report.json`, `report.md`, `channel-suggestions.txt`, and
`<phase>.stderr.log`.

### 2.1 Write `job.json` (convert relative dates to absolute dates yourself)

```bash
cat > "$RUN/job.json" <<'JSON'
{
  "topic": "migrating legacy code with llms",
  "queries": [
    "migrating legacy code with llms",
    "LLM legacy code migration",
    "AI code modernization"
  ],
  "window": {"after": "2026-11-02", "before": "2026-11-16"},
  "max_per_query": 40
}
JSON
```

Rules (`common.parse_job`; failures exit 2 before any network work):

- `topic`: non-empty string.
- `queries`: **at least 3 distinct** (case-insensitive, stripped) non-empty strings.
- `window.after` / `window.before`: absolute `YYYY-MM-DD`, `after <= before`.
  **You** turn "last two weeks"/"this month" into absolute UTC dates; scripts never
  interpret relative time. Compute them as of today, UTC.
- `max_per_query`: integer 1–200, default 40.
- Unknown top-level keys are rejected (catches a typo such as `"querys"`).
- **`rounds` is not a job key.** `common.parse_job` rejects it (unknown key). For an
  iterative run, record the round count and per-round query plan in `$RUN/plan.json`
  as described in §3.2; never add `rounds` to `job.json`.

### 2.2 Page step — mandatory attempt (see §4 for the full procedure)

Load the `browse` skill first if it is not already active. For each query, open one
browse tab sequentially, extract the results with `tools.browse.eval`, append each
returned hit object as one compact JSON object per line to `page-hits.txt`, and
close the tab. Do not write step files or cookie state; the connected browser
retains consent between queries. Feed `page-hits.txt` to `yt_find.py --page-hits`
later. If a query still yields 0 hits after one adapted retry, append
`# failed: <reason>` to `page-hits.txt`. If `tools.browse.status` reports no
connected browser, abort the page-step stage with a connection-required error and
nonzero status; do not append a failure line.

### 2.3 Web step — mandatory attempt

Use the web-search tool against YouTube watch pages with freshness, e.g. query:
`site:youtube.com/watch migrating legacy code with llms after:2026-11-02`.
Write the result URLs (one per line) or JSON hit objects to `web-hits.txt`:

```bash
# after the web-search tool returns, append one URL or JSON object per line
echo 'https://www.youtube.com/watch?v=<id>' >> "$RUN/web-hits.txt"
```

JSON hit objects may carry `url` or `videoId` plus optional `title`, `channel`,
`views_text`, `published_text`, `captured_at`, `snippet`. If the web tools fail,
write a single line:

```bash
echo '# failed: web search unavailable (<reason>)' >> "$RUN/web-hits.txt"
```

Both the page and web steps are **mandatory to attempt**. Their source status is
derived from the file: omitted flag → `not_provided`; any valid hit → `ok` (or
`degraded` if a `# failed:` line is also present); no valid hits → `failed`.

### 2.4 `yt_find.py` — discovery, dedupe, source summary

```bash
python3 scripts/yt_find.py \
  --job "$RUN/job.json" \
  --page-hits "$RUN/page-hits.txt" \
  --web-hits "$RUN/web-hits.txt" \
  --channels channels.txt \
  --summary-out "$RUN/sources.json" \
  [--no-dataapi] [--no-dataapi-channels] [--no-ytdlp] [--quota-out "$RUN/quota"] \
  > "$RUN/candidates.jsonl.tmp" 2> "$RUN/find.stderr.log" \
  && mv "$RUN/candidates.jsonl.tmp" "$RUN/candidates.jsonl"
```

`--channels` defaults to `<skill>/channels.txt`, so the explicit flag is optional.
Sources are processed in the fixed order `ytdlp`, `page`, `rss`, `web`, `dataapi`;
records are deduped by video ID (first sighting supplies hints, later sightings add
`sources`). Data API hints are fill-only and never overwrite an earlier source. If
**every** source yields zero candidates the script exits 4. Data API search and channel
uploads are **on by default**; opt out with `--no-dataapi` / `--no-dataapi-channels`
(§2.8).

### 2.5 `yt_verify.py` — hint pre-filter + authoritative fetch

Use the same absolute window as the job.

```bash
python3 scripts/yt_verify.py \
  --in "$RUN/candidates.jsonl" \
  --after 2026-11-02 --before 2026-11-16 \
  --prefiltered-out "$RUN/prefiltered.jsonl" \
  [--fetcher auto|dataapi|ytdlp] [--require-dataapi] [--quota-out "$RUN/quota"] \
  > "$RUN/verified.jsonl.tmp" 2> "$RUN/verify.stderr.log" \
  && mv "$RUN/verified.jsonl.tmp" "$RUN/verified.jsonl"
```

Optional: `--fetcher` (default resolved at runtime: yt-dlp unless
`VIDEO_SEARCH_DATAAPI=1`), `--require-dataapi` (strict alias for
`--fetcher dataapi`), `--quota-out PATH` (writes `PATH.verify.json`), `--jobs N`
(default = CPU count for yt-dlp, 1 for the Data API), `--cache PATH` (default
`${XDG_CACHE_HOME:-/cache}/video-search/cache.db`), `--no-cache`, `--no-prefilter`. The pre-filter
drops hints that provably cannot fall in the window (3-day margin) and records them
in `prefiltered.jsonl`. Throttling is adaptive: on HTTP 429 / bot-check the script
halves concurrency and retries with a 60 s exponential backoff (max 3 retries per
ID), then emits an error record.

For broad topics use `max_per_query` 10–20. When candidates exceed ~100, set
`VIDEO_SEARCH_BACKOFF_SCALE` (e.g. 2–4) to widen the retry and halving windows, and
consider `VIDEO_SEARCH_REQUEST_INTERVAL` (e.g. 1–2, seconds between fetch starts)
plus `--jobs 2`. Both variables are environment-only; `VIDEO_SEARCH_REQUEST_INTERVAL`
defaults to 0 (off).

### 2.6 `yt_rank.py` — filter, relevance gate, score, report

JSON (canonical) and Markdown, plus channel suggestions:

```bash
python3 scripts/yt_rank.py \
  --in "$RUN/verified.jsonl" --job "$RUN/job.json" \
  --prefiltered "$RUN/prefiltered.jsonl" --sources "$RUN/sources.json" \
  --channels-out "$RUN/channel-suggestions.txt" \
  > "$RUN/report.json.tmp" 2> "$RUN/rank.stderr.log" \
  && mv "$RUN/report.json.tmp" "$RUN/report.json"

python3 scripts/yt_rank.py \
  --in "$RUN/verified.jsonl" --job "$RUN/job.json" \
  --prefiltered "$RUN/prefiltered.jsonl" --sources "$RUN/sources.json" \
  --format md \
  > "$RUN/report.md.tmp" 2>> "$RUN/rank.stderr.log" \
  && mv "$RUN/report.md.tmp" "$RUN/report.md"
```

Useful knobs (all present in the CLI): `--top 8`, `--min-duration 60`,
`--min-term-hits 2`, `--age-damping 2.0`, `--channel-weight weights.txt`,
`--format json|md`. Each input ID lands in exactly one place, evaluated in order:
`errors` → `unverifiable` → `out_of_window` → `excluded_kind` → `too_short` →
`filtered_irrelevant` → ranked (ranked beyond `--top` is counted in `below_top`).

### 2.7 Channel review and merge

Review `"$RUN/channel-suggestions.txt"`: delete lines for channels that are
off-topic or one-off. Then merge the survivors:

```bash
python3 scripts/channels_merge.py \
  --channels channels.txt --in "$RUN/channel-suggestions.txt"
```

This takes an exclusive lock, unions tags by channel ID, preserves comments and
invalid lines, writes atomically, and prints `{"added":n,"updated":m,"unchanged":k}`
to stderr.

### 2.8 Data API mode (default when configured)

Both phases use the official YouTube Data API v3 by default once a credential is
configured; with no credential the Data API sources are `skipped` and verification
falls back to yt-dlp. The Data API shares the same Google Cloud
project/account as `save-youtube-playlist`; it defaults to a **public-read API key**
with no user context, and yt-dlp never receives cookies or account credentials. All
configuration is environment-only (never argv).

#### Discovery (`yt_find.py`)

- `--dataapi` (**default on**) — add `search.list` date-ordered topic results (1
  call/page, `order=date`). Additive: yt-dlp/page/web still run unless `--no-ytdlp`.
  Disable with `--no-dataapi`.
- `--dataapi-channels` (**default on**) — add `channels.list` + `playlistItems.list`
  uploads. For that run it **replaces RSS** (the `rss` summary becomes `skipped`,
  "replaced by --dataapi-channels"); `--channels` still selects channels. Disable with
  `--no-dataapi-channels` to keep RSS.
- `--no-ytdlp` — skip yt-dlp discovery (the `ytdlp` summary becomes `skipped`,
  "disabled by --no-ytdlp").
- `--quota-out PATH` — write the quota ledger to `PATH.find.json`.

Exactly one merged `dataapi` summary is emitted per run. Data API hints are
**fill-only** and rank below yt-dlp/page/RSS/web. Discovery has **no strict mode**: if
the flags are passed without credentials, or credentials are present but invalid, the
`dataapi` summary is `skipped` with a remedy note and the other sources continue.

#### Verification (`yt_verify.py`)

- `--fetcher {auto,dataapi,ytdlp}` — argparse default is a sentinel resolved at
  runtime: an explicit `--fetcher` wins; else `--require-dataapi` → `dataapi`; else
  `auto` (Data API when a credential is usable, else yt-dlp).
- The auth mode defaults to `oauth` when a token file exists (no environment
  variable needed), and to `auto` otherwise. `auto` uses an API key only and never
  selects OAuth; override with `VIDEO_SEARCH_DATAAPI_AUTH=auto|key|oauth|off`.
- `--require-dataapi` — strict alias for `--fetcher dataapi`. Combining it with an
  explicit `--fetcher auto` or `--fetcher ytdlp` is a usage error (exit 2).
- `videos.list` fetches up to 50 IDs per call, 1 unit/call. Data API output is in
  **input order**; yt-dlp keeps completion order. One fetcher per invocation.
- The verification cache is keyed `(id, origin)` with `origin` `ytdlp`/`dataapi`, so a
  Data API record is never served to a yt-dlp run, or vice versa.
- `--quota-out PATH` — write the quota ledger to `PATH.verify.json`.

`VIDEO_SEARCH_REQUEST_INTERVAL` and `VIDEO_SEARCH_BACKOFF_SCALE` are yt-dlp
throttling knobs and are ignored in Data API mode.

#### Environment variables

| Variable | Default | Meaning |
|---|---|---|
| `VIDEO_SEARCH_DATAAPI_KEY` | unset | API key for public reads (sent as a header, never in the URL). |
| `VIDEO_SEARCH_DATAAPI` | unset | `1` is a compatibility alias; the fetcher already defaults to `auto`. |
| `VIDEO_SEARCH_DATAAPI_AUTH` | `oauth` if a token exists, else `auto` | `oauth` (default with a token, no env needed), `auto` (key only; never OAuth), `key`, `off` (never use the API). |
| `VIDEO_SEARCH_DATAAPI_OAUTH_TOKEN` | `$SAVE_YT_CONFIG/token.json` | Reused refresh/access token override. |
| `VIDEO_SEARCH_DATAAPI_OAUTH_CLIENT` | `$SAVE_YT_CONFIG/client-secret.json` | OAuth client override. |
| `SAVE_YT_CONFIG` | `/data/save-youtube-playlist` | Shared config dir for the token and client secret. |
| `VIDEO_SEARCH_REGION` | unset | Optional `regionCode` for `search.list`; also drives the `regionRestriction` check. |
| `VIDEO_SEARCH_RELEVANCE_LANG` | unset | Optional `relevanceLanguage`. |
| `VIDEO_SEARCH_SAFESEARCH` | `none` | `none\|moderate\|strict`; `none` matches yt-dlp default. |
| `VIDEO_SEARCH_LIVE` | unset | Test only: `1` enables the opt-in live smoke test. |

#### Quota and bounds

Default allowance is **10,000 units/day**; `search.list` draws from a **separate
100-calls/day** bucket. **Every attempt counts**, including retries and non-2xx
responses. `videos.list` costs 1 unit per call of up to 50 IDs;
`channels.list`/`playlistItems.list` cost 1 unit/call; `search.list` costs 1 bucket
call/page. The project is **shared with `save-youtube-playlist`** writes
(`playlists.insert`/`playlistItems.insert`, roughly 50 units each), which draw on the
same 10,000-unit pool.

Worked example — 8 queries, `max_per_query=40`, 150 survivors, 30 channels:

| Operation | Calls | Bucket |
|---|---|---|
| `search.list` 8 × 1 page | 8 | Search 8/100 |
| `channels.list` 30 IDs in one ≤50-ID call | 1 | 10,000: 1 |
| `playlistItems.list` 30 × ~1 page | ~30 | 10,000: ~30 |
| `videos.list` 150 ÷ 50 | 3 | 10,000: 3 |
| **Total** | ~42 | Search 8/100; main ~34/10,000 |

Search calls per job = Σ over queries of the pages actually collected (at least 1).
With the default 8 queries and `max_per_query=40` (1 page/query) that is 8 calls/job,
so a search-only run fits about **12 jobs/day** (`floor(100/8)`). Raising
`max_per_query` above 50 raises pages per query: `200` gives 4 pages/query, 32
calls/job, about **3 jobs/day**. Retries add more. The search bucket, not the
10,000-unit pool, is the first limit at scale.

#### Events and exit codes

`yt_find.py` emits one `SourceSummary` line per source, now in order `ytdlp`, `page`,
`rss`, `web`, `dataapi`. The Data API phase emits two event kinds on stderr:

```json
{"event":"dataapi_quota","phase":"find|verify","search_calls":8,"units":34,"search_limit":100,"units_limit":10000}
{"event":"dataapi_retry","phase":"find|verify","endpoint":"search.list","attempt":1,"status":429,"reason":"rateLimitExceeded"}
```

`dataapi_quota` is emitted exactly once per phase, at phase end. `dataapi_retry` is
emitted once per retry, immediately before the backoff sleep. A terminal
`quotaExceeded`/`dailyLimitExceeded` stops calls, turns the remainder into
`ErrorRecord`s (exit 0), writes the ledger, and prints a loud stderr line naming the
bucket and the midnight-PT reset; it never sleep-retries into the next day.

Verification exit codes:

| Situation | `auto`/`ytdlp` | strict (`dataapi`/`--require-dataapi`) |
|---|---|---|
| Normal completion, incl. per-record errors and quota mid-run | 0 | 0 |
| Credentials absent or present-but-invalid | fall back to yt-dlp (0) | 3 |
| API auth/config error before any record | restart once as yt-dlp (0) | 3 |
| Same auth error after records emitted | partial `ErrorRecord`s (0) | 3 |
| `quotaExceeded` / transport/5xx after retries | partial `ErrorRecord`s (0) | 0 per-record errors |
| Usage error (bad window/ID, `--require-dataapi --fetcher auto\|ytdlp`) | 2 | 2 |

Discovery exits: usage 2; all sources zero candidates 4. A single source failing does
not change the exit code.

#### Setup and troubleshooting

Enable once: in Google Cloud Console enable **YouTube Data API v3**, create an **API
key**, restrict it to that API (application "None" or a server IP), and export
`VIDEO_SEARCH_DATAAPI_KEY`. For OAuth (the default when configured), run
`save_playlist.py auth` in the `save-youtube-playlist` skill once; a present
`token.json` is selected automatically with no environment variable. Keep the
token at mode `0600`; group/other-readable tokens warn.

| Symptom | Cause | Remedy |
|---|---|---|
| `SERVICE_DISABLED` / `accessNotConfigured` | API not enabled | Enable YouTube Data API v3; ensure billing if required. |
| `keyInvalid` | bad/rotated key | Recreate the key; update `VIDEO_SEARCH_DATAAPI_KEY`. |
| `ipRefererBlocked` | key restricted to a different IP/referrer | Use application "None" or the current server IP. |
| `quotaExceeded` / `dailyLimitExceeded` | bucket exhausted | Wait for the midnight-PT reset; lower queries or `max_per_query`. |
| `invalid_grant` | refresh token expired (Testing apps ~7 days) | Re-run `save_playlist.py auth` or publish the OAuth app. |
| Data API `skipped` in discovery | no credentials, or present-but-invalid credentials | Set the key / run auth; other sources still run. |
| `auto` chose yt-dlp with a warning | present-but-invalid credentials, or `AUTH=off` | Fix/remove credentials, or unset `off`; read the warning. |

If a required Data API run has no usable credential, strict mode exits 3 and
non-strict mode falls back to yt-dlp. With `--require-dataapi`, a missing or invalid
key is always exit 3.

## 3. Query fan-out (at least 3 variants)

YouTube search recall is poor; a single query misses whole families of results. At
least **3 distinct queries** are required (`common.parse_job`), but selection is not
arbitrary: `topic` + every query are tokenized into the **relevance term set**
(`common.extract_terms`, see §7.1), so each query is dual-use — a retrieval string
*and* admission vocabulary. A **thin** query set causes **gate starvation**:
genuinely on-topic videos are filtered because their words never entered the term
set. An **over-broad** set fails the other way: it floods the gate with loose
matches (see §3.1).

Design the set deliberately; the full method, a copy-paste prompt, and the measured
before/after live in [`QUERY_DESIGN.md`](QUERY_DESIGN.md). In brief, choose one query
per semantic sub-cluster (maximal marginal relevance: close to the topic, far from
the queries already chosen):

1. **Anchor** — the exact topic phrase (`"migrating legacy code with llms"`).
2. **Insider** — the jargon practitioners actually type, not the user's lay wording
   (`"LLM legacy code modernization"`).
3. **Entities** — real named tools/frameworks/people/orgs/benchmarks
   (`"OpenRewrite AI refactoring"`, `"TLA+ verification"`).
4. **Build** — how-to / implementation register (`"migrating codebase with LLM"`).
5. **Assess** — benchmark / release / comparison / post-mortem register.
6. **Edge** — an adjacent or contrarian concept a good result would still match.

Prefer rare, high-IDF tokens: common words land in YouTube's generic centroid and
enlarge the gate without adding *discriminating* signal. Remember `extract_terms`
rules — hyphens split, a trailing `s` folds for any word of length ≥ 4 that does not
end in `ss` (`personalities` → `personalitie`, `crisis` → `crisi`), and filler
(`best`, `guide`, `tutorial`, `2026`) weakens the gate. 5–8 queries is the practical
range; when Data API discovery is enabled, each costs ≥ 1 `search.list` call
(100/day bucket).

### 3.1 Precision guard (story-like topics)

A broad lane set raises recall *and* false positives. Narrative topics ("stories",
"cases", "documentaries") are the worst offenders: serialized fiction dramas and
listicles share words like `identity` / `story` / `psychology` and can pass a
two-term gate. After ranking:

- Review `results` titles for fiction markers (`drama`, `full movie`, `ENG SUB`,
  episode numbers) and veto the offending channel names in `channel-suggestions.txt`
  before merging (§2.7).
- If precision is poor, re-rank with `--min-term-hits 3` — cheap: re-ranking re-reads
  `verified.jsonl` and performs no fetching. Expect it to drop legitimate video
  essays too; compare both reports rather than trusting either blindly.
- Do **not** add broad words (`story`, `drama`) to `queries` to "fix" this; that
  enlarges the gate and makes it worse.

### 3.2 Multi-round search & review (iterative refinement)

A single fan-out bets on one vocabulary. For iterative requests, run the pipeline as a
loop: discover, review, rewrite lanes, carry candidates forward. Each round is an
ordinary job; the loop and audit trail live in `$RUN/plan.json`, never `job.json`.

#### 3.2.1 Parse the request and seed `plan.json`

Precedence (first match): explicit integer ("3 rounds", "at least 4") → N, capped at
5; other iterative wording ("iterate", "a few/multiple rounds", "keep refining",
"refine your search terms") → 3; "a couple" → 2; no iterative wording → 1. "At least
N" may still stop early per §3.2.5. Never exceed 5 unconfirmed. Parse the
shortlist size ("top 5") as `target`; it drives `--top`, not the round count.

```bash
cat > "$RUN/plan.json" <<'JSON'
{
  "topic": "live coding demonstrations",
  "target": 5,
  "rounds_requested": 3,
  "window": {"after": "2026-06-10", "before": "2026-12-10"},
  "max_per_query": 40,
  "fetcher": "auto",
  "stop": {"max_rounds": 5, "min_new_ids": 1},
  "rounds": []
}
JSON
```

`fetcher` must match the rounds' `--fetcher`. Maintain the file: append
one `{"round": n, "queries": [...], "new_unique_ids": d, "gate_passed": g,
"source_gaps": ["page"], "note": "..."}` per completed round (add `"dead": true` for a
dead round), then validate:

```bash
python3 scripts/rounds.py validate-plan "$RUN/plan.json"
```

`common.validate_plan` (tested in `tests/test_rounds.py`) enforces this schema:
1–5 rounds, ≥3 distinct queries each, integer counters, fetcher enum.

#### 3.2.2 Per-round loop

For round `n` (1…N), set `RD="$RUN/round-0$n"` and follow §2.2–§2.6 with `$RD` and this
run's dates; page-step queries run sequentially with one browse tab per query, and
the connected browser retains consent between queries. Rank round reports with
`--top <max(target, 10)>`.

1. **Plan queries.** Round 1 is the normal §3 lane set; later rounds keep lanes that
   produced gate-passers, drop/rewrite dead or mismatched ones, and add synonyms or
   entities seen in results. Keep ≥3 distinct queries, same `topic` and window; if
   fewer, merge two lanes rather than repeating one.

2. **Run discovery with a dead-round branch.** `yt_find.py` exits 4 when every source
   yields zero candidates; that is a dead round, not a fatal error:

   ```bash
   if python3 scripts/yt_find.py --job "$RD/job.json" \
     --page-hits "$RD/page-hits.txt" --web-hits "$RD/web-hits.txt" \
     --channels channels.txt --summary-out "$RD/sources.json" \
     > "$RD/candidates.jsonl.tmp" 2> "$RD/find.stderr.log"; then rc=0; else rc=$?; fi
   case "$rc" in
     0) mv "$RD/candidates.jsonl.tmp" "$RD/candidates.jsonl" ;;
     4) rm -f "$RD/candidates.jsonl.tmp" ;;  # dead: record with "dead": true; §3.2.5
     *) exit "$rc" ;;
   esac
   ```

   Then run §2.5/§2.6. `round-*/candidates.jsonl` may be absent.

3. **Review evidence.** Read `$RD/report.json` `results[]`, footer buckets (lists)
   and `below_top` (§7); join `filtered_irrelevant` ids (they carry only
   `id` + `term_hits`) back to `$RD/verified.jsonl`. Read source `status`/`note`
   in `$RD/sources.json` and `$RD/find.stderr.log` (§6).

4. **Refine.** Expand promising lanes with observed jargon/entities; drop a dead lane
   (0 candidates, or all `filtered_irrelevant` with `term_hits: 0`); rewrite a
   mismatch instead of adding broad words; add a lane for starvation; re-rank at
   `--min-term-hits 3` for noise (§3.1, §7.1).

5. **Carry forward.** Dedupe by video **ID**, never URL. The cache is keyed `(id,
   origin)` with a 6 h TTL, so a re-seen ID hits only within 6 h and for the same
   fetcher; keep round files immutable and build the union at the end.

#### 3.2.3 Build the final union job

The gate is computed primarily from `topic` + the *job's* queries (term hits, the
exact-topic substring, or ≥2 sources; §7.1). Use every round's queries, or later
rounds' legitimate vocabulary is filtered:

```bash
python3 scripts/rounds.py prepare --run "$RUN"
```

`prepare` validates `plan.json`, then writes `final-job.json` (round queries deduped
case-insensitively in round order) and `all-sources.json` (all rounds' summaries
concatenated; sources may repeat).

`prepare` skips rounds marked `"dead": true`, keeping the trail without widening the
gate. If the union grows past ~10–12 queries, keep lanes that actually produced
gate-passers; an over-broad term set floods the gate (§3.1, §7.1).

#### 3.2.4 Final top-N (dedupe merges sources)

Merge candidates by ID, unioning `sources` and keeping the most precise `date_hint`
(`exact` > `day` > `coarse`); verify once, rank once. An empty union: report zero
results; skip verify/rank.

```bash
python3 - "$RUN" > "$RUN/all-candidates.jsonl.tmp" <<'PY'
import glob, json, os, sys
run = sys.argv[1]
rank, by_id = {"exact": 3, "day": 2, "coarse": 1}, {}
for path in sorted(glob.glob(os.path.join(run, "round-*", "candidates.jsonl"))):
    for line in open(path, encoding="utf-8"):
        line = line.strip()
        if not line:
            continue
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            continue
        vid = rec.get("id")
        if not vid:
            continue
        cur = by_id.get(vid)
        if cur is None:
            by_id[vid] = rec
            continue
        for src in rec.get("sources") or []:
            if src not in cur["sources"]:
                cur["sources"].append(src)
        hint = rec.get("date_hint")
        old = (cur.get("date_hint") or {}).get("precision")
        if hint and rank.get(hint.get("precision"), 0) > rank.get(old, 0):
            cur["date_hint"] = hint
for rec in by_id.values():
    print(json.dumps(rec, ensure_ascii=False))
PY
mv "$RUN/all-candidates.jsonl.tmp" "$RUN/all-candidates.jsonl"

eval "$(python3 scripts/rounds.py vars --run "$RUN")"

python3 scripts/yt_verify.py --in "$RUN/all-candidates.jsonl" \
  --after "$AFTER" --before "$BEFORE" --fetcher "$FETCHER" \
  --prefiltered-out "$RUN/prefiltered.jsonl" \
  > "$RUN/all-verified.jsonl.tmp" 2> "$RUN/verify.stderr.log" \
  && mv "$RUN/all-verified.jsonl.tmp" "$RUN/all-verified.jsonl"

python3 scripts/yt_rank.py --in "$RUN/all-verified.jsonl" \
  --job "$RUN/final-job.json" --top "$TARGET" \
  --prefiltered "$RUN/prefiltered.jsonl" --sources "$RUN/all-sources.json" \
  > "$RUN/report.json.tmp" 2> "$RUN/rank.stderr.log" \
  && mv "$RUN/report.json.tmp" "$RUN/report.json"
```

`--sources` is the `prepare`d per-round availability union; `--prefiltered` is the final verify's
own window evidence. With `--no-prefilter`, omit it and label the report "prefilter
evidence omitted"; never omit `--sources` silently. Re-verification is cheap only
within 6 h and the same `--fetcher`; otherwise every ID re-fetches.

Present `target` rows (fewer only with a reason): `published`, frozen `views` +
`fetched_at`, channel, score, `url`; then the refinement trail (queries, new unique
IDs, gate delta, why) and honest gaps (dead rounds, `failed`/`degraded` sources,
`filtered_irrelevant`/`unverifiable` counts, `unknown` fields). Never fabricate or pad.

#### 3.2.5 Stopping and termination rules

Stop after `rounds_requested` (at most `stop.max_rounds`), or earlier — say which rule:

- a round's `new_unique_ids` (candidate IDs not seen in any earlier round) is
  `< stop.min_new_ids` (default 1, i.e. zero new IDs);
- the next round's search bucket cannot fund `Σ(Q_r × pages_r)` for all remaining
  rounds plus one retry per round (§2.8);
- a terminal `quotaExceeded`/`dailyLimitExceeded` (loud stderr reason + `ErrorRecord`s;
  events are `dataapi_quota`/`dataapi_retry`, §2.8) or repeated `429`s;
- the mandatory page/web/Data API sources are `failed`/`degraded` enough that another
  round queries blind.

Always run ≥1 round, never pad a shortfall; report "only M of N qualify because …".
`new_unique_ids` is gate-independent: stopping never compares ranks from different
gate vocabularies.

#### 3.2.6 Worked example

"top 5, last 6 months, 3 rounds": `target=5`, `rounds=3`; window = today−6 months →
absolute dates (§2.1). Run 3 derived rounds, recording `new_unique_ids`/gate deltas; if
round 2 adds zero new IDs, stop and say so. Final: union job → merged dedupe → verify →
`--top 5`; present five rows plus trail and gaps.

#### 3.2.7 Quota

Rounds multiply `search.list` calls: budget `Σ(Q_r × pages_r)` plus one retry per round
(§2.8). Change queries each round—repeats still cost a call—and widen
`VIDEO_SEARCH_BACKOFF_SCALE` for yt-dlp (§2.5).

## 4. The page step (mandatory attempt)

Load the `browse` skill before this step if it is not already active; it owns the
`tools.browse.*` contract. The page step uses the user's connected real browser,
one sequentially processed tab per query, with no custom `allowedOrigins` and no
persisted step or cookie files. Check `tools.browse.status` first: if no browse
browser is connected, abort the page-step stage with a clear connection-required
error and nonzero status; do not write a `# failed:` line for this case.

### 4.1 Pick the `sp` date filter

- window length **≤ 7 days** → `sp=EgIIAw%3D%3D` ("This week");
- otherwise → `sp=EgIIBA%3D%3D` ("This month").

`sp` is YouTube's opaque filter parameter. The page step does not enforce the
window; `yt_verify.py` and `yt_rank.py` do, on exact dates.

### 4.2 One query, one tab

Process each query in order:

1. Open the results URL with `tools.browse.navigate`, passing `group: "video-search"`,
   `waitUntil: "domcontentloaded"`, and a 90 s timeout. Use the URL-encoded query in
   `search_query`; keep the returned tab id. Do not set `allowedOrigins`, because a
   consent or account redirect would be refused.

   ```text
   https://www.youtube.com/results?search_query=<urlencoded-query>&sp=<sp-filter>
   ```

2. Handle consent automatically: take a `tools.browse.snapshot`, click the visible
   "Accept all" or "Reject all" control when present, and snapshot again if the page
   changed. Refs expire on navigation or DOM changes, so never reuse a stale ref.

3. Wait for results to render (`tools.browse.wait_for` with `load: "settle"`, timeout
   90 s), then call `tools.browse.scroll` with `to: "bottom"` five times, pausing
   about 1500 ms between calls so continuations load. Scrolled results are **not** in
   `ytInitialData` alone.

4. Extract with `tools.browse.eval` in `world: "main"` (90 s timeout). Prepend the
   contents of `scripts/snippets/yt_results.js` to the expression, then run the
   canonical expression:

   ```js
   (() => {
     const n = new Date().toISOString();
     const a = ytExtract(window.ytInitialData || {}, n);
     const seen = new Set(a.map((h) => h.videoId));
     return a.concat(ytExtractDom(document, n).filter((h) => !seen.has(h.videoId)));
   })()
   ```

   `ytExtract` walks `ytInitialData`, `ytExtractDom` adds anchors loaded by
   scrolling, and duplicates collapse by `videoId`. Each hit carries `captured_at`.
   The tool returns the array as `{ "value": [...] }`.

5. Append each returned hit object to `page-hits.txt` as its own compact JSON line
   (not the enclosing array and not a steps wrapper), then close the tab with
   `tools.browse.tabs` (`action: "close"`, `tab: <id>`). Close the tab on failure
   paths too.

### 4.3 If a query yields 0 hits (inspect → adapt → retry once)

Do not write a dump file; inspect through `tools.browse.eval` on the same tab:

- page text: `document.body?.innerText ?? ""`, truncated to 4000 characters;
- raw initial data: `JSON.stringify(window.ytInitialData ?? null)`, truncated to
  20000 characters.

The first shows what the user sees; the second shows the raw `ytInitialData`.

- **Bot check**: text contains "confirm you're not a bot" / "Sign in to confirm" →
  close the tab, append `# failed: bot check on results page` to `page-hits.txt`, and
  continue with the next query (slow down, fewer parallel calls).
- **Consent wall**: text still shows the consent dialog → snapshot, click the exact
  button label you observe, and retry once.
- **Page structure changed**: search the initial data for objects carrying a string
  `videoId`, and the DOM for `a[href*="/watch?v="]`. Adapt the `tools.browse.eval`
  expression to read those fields into the same hit shape
  (`{videoId, url, title?, channel?, views_text?, published_text?, captured_at}`),
  then retry once.
- **Still 0 hits**: close the tab, append `# failed: <reason>` to `page-hits.txt`,
  and continue with the other sources. A `# failed:` line makes that source
  `degraded` if other hits exist, `failed` if none do.

`ytInitialData` and the DOM are both first-class: older layouts use `videoRenderer`,
newer ones `lockupViewModel`; scrolling-loaded results exist only in the DOM.

## 5. The web step (mandatory attempt)

Scripts cannot call MCP tools, so **you** run the web-search tool and write the
results. Use a query with `site:youtube.com/watch` plus a freshness filter, e.g.:

> `site:youtube.com/watch migrating legacy code with llms after:2026-11-02`

Write accepted results to `web-hits.txt` as URLs (one per line) or as JSON objects
(`url` or `videoId`, optionally `title`, `channel`, `views_text`, `published_text`,
`captured_at`, `snippet`). Accepted URL forms: `youtube.com/watch?v=`,
`m.youtube.com/watch?v=`, `youtu.be/<id>`, `youtube.com/shorts/<id>`,
`youtube.com/live/<id>`, `youtube.com/embed/<id>`.

If the tools fail entirely, write `# failed: <reason>`. Never invent URLs to fill
the file — an empty file with a `# failed:` line is correct and honest.

## 6. Reading stderr

Each phase's stderr is machine-readable-ish and tells you what to fix.

### `yt_find.py` (`find.stderr.log`)

One JSON `SourceSummary` line per source, in order `ytdlp`, `page`, `rss`, `web`,
`dataapi`:

```json
{"source": "ytdlp", "queries": 3, "candidates": 87, "status": "ok", "note": null}
```

- `ok` — source contributed as expected (for `dataapi`, every attempted query
  exhausted its pages or reached `max_per_query`, or channel uploads stopped after
  two consecutive pages wholly before the window; zero items still counts as `ok`).
- `degraded` — some queries failed, no JS runtime resolved, a `# failed:` line is
  also present, or channel pagination was truncated (page cap / repeated page
  token); read `note` for the reason.
- `failed` — zero valid hits for that source; `note` names the failures.
- `not_provided` — you did not pass `--page-hits`/`--web-hits` (the page and web
  steps are mandatory to attempt), or both Data API discovery paths were disabled
  with `--no-dataapi --no-dataapi-channels`.
- `skipped` — RSS only: no channel tag matched (`note: "no channel tags matched"`),
  or `--dataapi-channels` replaced it. Data API: no credentials or present-but-invalid
  credentials (remedy in `note`); `--no-ytdlp` makes `ytdlp` `skipped`. Add matching
  tags/channels in §8 or accept that the source contributed nothing.

The `dataapi` summary merges the search and channel sub-paths: `queries` counts search
queries attempted (0 when only `--dataapi-channels` ran), and channel counts are named
in `note`. When both sub-paths run, the merged status is the worst of the two.

With any Data API flag, stderr also carries `dataapi_quota` once per phase and
`dataapi_retry` once per retry (schemas in §2.8).

Also possible: `video-search: <warning>` lines for unparseable hit/JSON lines and
invalid `channels.txt` lines.

### `yt_verify.py` (`verify.stderr.log`)

- Progress, one JSON line per event:
  `{"id": "<id>", "status": "ok"|"cached"|"error"|"retry"|"prefiltered"}`.
- Throttle event: `{"event": "throttle", "jobs": <n>, "reason": "<matched>"}` — the
  script halved concurrency; this is expected under load, not a failure. Data API mode
  emits no `throttle` events; it uses `dataapi_retry` and one `dataapi_quota` at phase
  end instead (§2.8).
- Fetcher line: `video-search: fetcher=dataapi (credential resolved (key))` (or
  `fetcher=ytdlp (...)`), naming the chosen backend and why.
- `WARNING: no supported JavaScript runtime resolved; every verification record is degraded`
  — enable Bun (`/bin/bun` in the container) or set
  `YT_DLP_JS_RUNTIME=bun:/bin/bun`; records are marked `degraded: true`.
- `No supported JavaScript runtime` passthrough — same remedy.
- `WARNING: cache disabled: …` — the SQLite cache could not be opened; verification
  still works but is uncached.

Per-record errors land in `verified.jsonl` as `ErrorRecord`s (`{"id", "error",
"fetched_at", "sources"}`); they do not change the exit code and are reported in the
`errors` footer bucket.

### `yt_rank.py` / `channels_merge.py`

`yt_rank.py` exits 2 with `video-search: <reason>` on unreadable/invalid inputs.
`channels_merge.py` prints merge stats to stderr and warnings for preserved invalid
lines.

## 7. Interpreting the report

`report.json` is canonical; `report.md` is the same data for humans. Fields:

- `results[]`: `rank`, `title`, `url`, `channel`, `channel_id`, `published` (UTC
  date), `views`, `views_per_day`, `score`, `duration_s`, `kind`, `description`,
  `sources`, `degraded`, `fetched_at`.
- `score = view_count × channel_weight / (age_days + k)`, where `age_days` is a float
  from `fetched_at − published_at`, `k` = `--age-damping` (default 2.0), and
  `view_count: null` counts as 0 for scoring. Sort is `score` desc, then
  `view_count` desc, then `id` asc. `score` is rounded to 1 decimal only at output.
- `views_per_day = view_count / max(age_days, 1)` — **display only**, not the sort
  key. Raw `views` is the frozen count from the fetch; it drifts within minutes, so
  always cite `fetched_at` alongside it.
- `kind: "vod"` — a finished livestream (was_live). It is kept and flagged; `live`,
  `upcoming`, and `restricted` are excluded into `excluded_kind`.
- `sources[]`: per-source `status` and `note`, copied from discovery (the values are
  `ytdlp`, `page`, `rss`, `web`, `dataapi`). Report gaps to the user honestly (e.g.
  "the results page failed; this list is yt-dlp + web only").
- `footer`: `out_of_window`, `unverifiable` (no `upload_date`), `errors`,
  `excluded_kind`, `too_short`, `filtered_irrelevant`, `prefiltered`, and the integer
  `below_top`. Every input ID appears in exactly one of `results`, `below_top`, or a
  footer bucket — no silent drops.

Never invent a title, view count, or date. If a value is missing it is `null` in
JSON and `"unknown"` in Markdown.

If `filtered_irrelevant` looks wrong (good videos dropped), re-rank without
re-verifying — the verified data is already on disk:

```bash
python3 scripts/yt_rank.py \
  --in "$RUN/verified.jsonl" --job "$RUN/job.json" \
  --prefiltered "$RUN/prefiltered.jsonl" --sources "$RUN/sources.json" \
  --min-term-hits 1 --format md
```

Use `--min-duration 0` to include Shorts, and `--top N` to widen the ranked list.

### 7.1 What the relevance gate actually matches

`yt_rank.py` computes `term_hits` from **title + description only**, tokenized by
`common.extract_terms`: lowercased, split on non-`[a-z0-9+#.]`, trailing `-s` folded
(any word, length ≥ 4, not `-ss`), stopwords dropped. The gate passes a record when `term_hits >= --min-term-hits`
(default 2), **or** the title+description contains the exact lowercased `topic`
string, **or** the record has ≥ 2 distinct sources. Consequences:

- **Mostly-English matching.** A non-English title/description **usually** yields
  `term_hits: 0` and lands in `filtered_irrelevant` — unless it also matches the exact
  topic substring or has ≥ 2 sources, and ASCII tokens/digits inside it still count.
  Observed: a 112k-view Chinese-language identity story. Read the bucket and
  hand-verify; never invent English metadata.
- **Fiction / homonym false positives.** Serialized dramas matching `identity` +
  `story`, or unrelated "identity" (cybersecurity, games, politics), can pass two
  terms. Vet `results` and `channel-suggestions.txt` (§3.1) instead of trusting the
  gate blindly.
- **Gate starvation.** The opposite failure: a too-thin query set cannot admit
  legitimate videos that use different vocabulary (`term_hits: 1` on an obviously
  relevant item). Add the missing lane/synonym to `job.queries` and re-discover, or
  use `--min-term-hits 1` for a one-off inspection.
- Keep `topic` canonical: it is matched as an exact lowercase substring, so a casual
  phrasing rarely triggers the bypass.

## 8. Growing `channels.txt`

`yt_rank.py --channels-out` writes one suggestion line per distinct non-null
`channel_id` among the ranked results, in rank order:

```
<channel_id> <tag1> … <tag5>  # <channel name> — added <YYYY-MM-DD> from <topic-slug>
```

Tags are the five most frequent job terms (excluding any starting with `#`); the
date is the date part of the newest `fetched_at` among results (deterministic, not
wall clock). These are **candidates**, not facts:

1. Open `channel-suggestions.txt` and delete lines for channels that are off-topic
   or one-off for this topic.
2. Merge the reviewed file with `channels_merge.py` (§2.7). Existing IDs get new
   tags unioned in (original order first) and keep their comment; new IDs are
   appended; comments, blank lines, and invalid lines are preserved verbatim.

`channels.txt` grammar: `<channel_id> <tag>...  # <name> — added <date> from <slug>`.
A line whose first non-space char is `#` is a comment; otherwise the comment starts
at the first whitespace-preceded `#`. IDs must match `^UC[0-9A-Za-z_-]{22}$`; tags
are lowercase and never start with `#`. Tags are folded like job terms before
matching (`news` matches as `new`). RSS and Data API channel uploads select a channel
when a tag is in the job term set, but a tag in the curated generic set (`story`,
`documentary`, `psychology`, `news`, `case`) selects only when the topic is that
single generic word (e.g. topic `psychology` or `news`). Any other topic — including
a multi-generic one such as `case story` — does not exempt the word, so broad
words cannot pull unrelated clusters (true crime, news). Use **job-vocabulary tokens**
as tags (`lean`, `rust`, `llm`, not `Lean-FRO`). Never guess an ID: resolve it or
write `# unresolved: <name>`.

## 9. Manual fallback (raw yt-dlp)

If the pipeline cannot run, follow the same rules by hand — absolute date window,
full metadata as the authority, never invent data.

Relevance-ordered discovery (per query; `yt_find.py` falls back automatically from
the unsupported date-prefix form, and `yt_verify.py`'s prefilter drops out-of-window
items, so relevance-ordered results are expected):

```bash
yt-dlp --js-runtimes bun:/bin/bun \
  --flat-playlist --dump-json "ytsearch40:migrating legacy code with llms"
```

Authoritative metadata for one video:

```bash
yt-dlp --js-runtimes bun:/bin/bun \
  -J "https://www.youtube.com/watch?v=<id>"
```

Read `upload_date` (`YYYYMMDD`), `timestamp` (epoch seconds), `view_count`,
`duration`, `channel_id`, `live_status`, `was_live`, `availability`. Keep only
records whose `upload_date` falls inside the window (inclusive, UTC); exclude
`upcoming`/`live`/`restricted`; keep and flag finished livestreams (`vod`). The
`--js-runtimes bun:/bin/bun` flag is required for reliable extraction in the
container.

## 10. Refinement

See `README.md` for architecture, install/prereqs, tests, and the design's refinement
points (§10): channel pruning, ranking weights, relevance scoring (stemming/TF-IDF),
the optional YouTube Data API source, second-source verification, promoting proven
page extractions into `snippets/yt_results.js`, and a separate download consumer.

Scripts communicate through JSON/JSONL files. The only permitted Python cross-imports
are `common.py` plus the sibling `dataapi` and `dataapi_auth` modules; `dataapi_auth`
may import `dataapi._scrub`. Browser JavaScript is evaluated only by the agent, never
imported by Python.
