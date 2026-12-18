# video-search

A skill for finding, verifying, and ranking recent YouTube videos on a topic. It is
built for date-window questions ("what came out in the last two weeks?") and for
curated shortlists, and it deliberately fuses four discovery sources plus the YouTube
Data API pathway (on by default once credentials are configured) before trusting
anything:

1. **yt-dlp relevance-ordered search** — `ytsearchN:<query>`; `yt_find.py` falls
   back automatically from the unsupported date-prefix form, and `yt_verify.py`'s
   prefilter drops out-of-window items (relevance-ordered results are expected).
2. **The YouTube results page** — driven by the agent through a Playwright step
   runner with the page's `sp` date filter; finds videos yt-dlp misses.
3. **Channel RSS** — complete for channels you already follow (`channels.txt`).
4. **Web search** — only videos that gained external links, but a useful cross-check.
5. **YouTube Data API v3 (default when configured)** — `search.list` adds date-ordered
   results and `channels.list` + `playlistItems.list` replace RSS; `videos.list`
   replaces `yt-dlp -J` during verification. On by default once a credential is
   configured; opt out with `--no-dataapi` / `--no-dataapi-channels`; see
   [Data API mode](#data-api-mode-default-when-configured).

Full `yt-dlp -J` metadata (`upload_date`, `timestamp`, `view_count`, …) is
authoritative when yt-dlp is the fetcher; when the Data API fetcher is selected (the
default once credentials are configured), its `videos.list` records are authoritative
instead. Discovery output is
explicitly hint-shaped (`title_hint`, `date_hint`, …) so it cannot masquerade as
verified data.

**This skill never downloads media.** It reports age-restricted/members-only videos
rather than working around them. Data API mode authenticates with either a public-read API key or OAuth (OAuth is the
default when its token exists; see below); yt-dlp itself never receives
cookies or account credentials.

## Architecture and file map

```
video-search/
├── SKILL.md                      # agent-facing methodology + exact commands
├── README.md                     # this file
├── QUERY_DESIGN.md               # query-selection method, prompt, precision guard, failure modes
├── channels.txt                  # self-growing RSS channel list
├── scripts/
│   ├── common.py                 # THE CONTRACT: schemas, validators, pure helpers
│   ├── yt_find.py                # phase 1: discovery fan-out, hits ingestion, dedupe
│   ├── yt_verify.py              # phase 2: hint pre-filter + authoritative fetch, cache, throttling
│   ├── dataapi.py                # optional Data API client: HTTP, retries, mappers, quota ledger
│   ├── dataapi_auth.py           # optional Data API credentials: API key, OAuth token load/refresh
│   ├── yt_rank.py                # phase 3: filters, relevance gate, score, JSON/MD report
│   ├── channels_merge.py         # locked, atomic merge of reviewed channel suggestions
│   ├── rounds.py                 # multi-round plan validation + final union inputs (§3.2)
│   ├── browse.mjs                # generic Playwright step runner (fresh browser per call)
│   ├── snippets/
│   │   └── yt_results.js         # ytExtract(initialData, nowIso) + ytExtractDom(document, nowIso)
│   ├── package.json              # playwright pinned exactly 1.65.1
│   └── package-lock.json
└── tests/
    ├── fixtures/                 # real captures + synthetic_* edge cases + MANIFEST.md
    ├── stub_ytdlp.py             # fixture-replaying fake yt-dlp
    ├── check_rules.py            # mechanical rule lint (imports, excepts, pins, sha256)
    ├── test_contract.py          # schema + exact CLI-surface conformance
    ├── test_common.py
    ├── test_find.py
    ├── test_verify.py
    ├── test_rank.py
    ├── test_merge.py
    ├── test_snippet.mjs          # node --test: snippet against saved ytInitialData
    └── test_live.py              # opt-in live smoke test
```

Python scripts communicate only through JSON/JSONL files. `common.py` plus the
`dataapi*` modules are the only permitted local Python cross-imports; Node code is
reached only by the agent, never by Python. That keeps the Python side stdlib-only
and deterministic and leaves all browser fragility with the component that can adapt
at run time: the agent.

### Pipeline

```
job.json
  └─ yt_find.py   (yt-dlp + page-hits + RSS + web-hits [+ Data API], dedupe)
       → candidates.jsonl + sources.json
  └─ yt_verify.py (3-day hint pre-filter, SQLite cache, adaptive concurrency)
       → verified.jsonl (+ prefiltered.jsonl)
         fetcher=ytdlp (default): -J fetch
         fetcher=auto|dataapi:    videos.list, batches of ≤50, input-order output
  └─ yt_rank.py   (window/kind/duration/relevance filters, damped score)
       → report.json | report.md (+ channel-suggestions.txt)
  └─ channels_merge.py (after human/agent review of suggestions)
       → channels.txt
```

## Prerequisites

Verified in the container deployment:

- **Python 3.10+** — `python3` (the container image provides Python 3.15). Every
  script calls `common.require_python()` and exits 3 on older versions. For
  development on an older interpreter, set `VIDEO_SEARCH_ALLOW_PY=1`; do not use
  that in normal operation.
- **yt-dlp** on `PATH` (the container image ships `/usr/bin/yt-dlp`). Resolution
  order: `$YT_DLP` → `~/.local/bin/yt-dlp` → `PATH`.
- **Bun** at `/bin/bun` in the container. `common.resolve_js_runtime()` order is
  `$YT_DLP_JS_RUNTIME` → `deno` → `node` → `bun`; without a runtime, extraction is
  degraded and records are flagged.
- **Playwright `1.65.1`** (exactly) from the shared client package deployed under
  `/config/opencode/skills/node_modules` (built from `third_party/playwright`).
  Scripts resolve it upward from `skills/node_modules`; there is no per-skill
  `node_modules` and no `npm ci`. When `PLAYWRIGHT_WS_ENDPOINT` is set, browser
  scripts connect with `chromium.connect(endpoint)`; otherwise they launch a local
  Chromium (used by local development/tests).
- **Cache** — `${XDG_CACHE_HOME:-/cache}/video-search` (the image sets
  `XDG_CACHE_HOME=/cache`, so `/cache/video-search`). Run directories and the
  SQLite cache live there.
- **YouTube Data API v3 (optional)** — no extra packages (stdlib `urllib` only). It is on by default when a credential is present: either put a public-read API key in
  `VIDEO_SEARCH_DATAAPI_KEY`, or use the `save-youtube-playlist` OAuth token. One time,
  enable the API in Google Cloud Console (see
  [Data API mode](#data-api-mode-default-when-configured)). Without credentials the
  Data API sources are `skipped` and the other sources (or yt-dlp verification)
  continue.

No Python packages are installed or needed — standard library only. The shared
Playwright package is supplied by Bazel packaging, not installed at runtime.

## Quick start

All commands run from the skill root
(`/config/opencode/skills/video-search`). `SKILL.md` has the full,
copy-pasteable pipeline; in short:

1. Create a run directory under `${XDG_CACHE_HOME:-/cache}/video-search/runs/<topic-slug>-<UTC>`.
2. Write `job.json` with a topic, **≥ 3 distinct queries**, an **absolute**
   `window.after`/`window.before`, and `max_per_query`.
3. Run the mandatory **page** and **web** steps, writing `page-hits.txt` and
   `web-hits.txt` (append `# failed: <reason>` if they fail).
4. `python3 scripts/yt_find.py --job … --page-hits … --web-hits …`
   (plus `--summary-out`), writing `candidates.jsonl`.
5. `python3 scripts/yt_verify.py --in … --after … --before …`.
6. `python3 scripts/yt_rank.py --in … --job …` for `report.json`, then
   again with `--format md` for `report.md` and `--channels-out` for suggestions.
7. Review `channel-suggestions.txt`, then run `channels_merge.py`.

Results land in `report.json` (canonical) and `report.md` (for humans). `score` is
`views × channel_weight / (age_days + k)`; `views_per_day` is display-only. Every
input ID appears in `results`, `below_top`, or exactly one footer bucket.

For iterative multi-round requests (`plan.json`, union dedupe, stopping rules), see
[`SKILL.md`](SKILL.md) §3.2.

## Data API mode (default when configured)

The YouTube Data API v3 is enabled by default once a credential is configured; with
no credential the Data API sources are `skipped` and verification falls back to
yt-dlp. Discovery flags can be disabled per run (`--no-dataapi`,
`--no-dataapi-channels`).

### One-time setup

1. In Google Cloud Console, enable **YouTube Data API v3**.
2. Create an **API key** under *APIs & Services → Credentials*.
3. Restrict the key: API = YouTube Data API v3; application = "None" or a fixed
   server IP. Do not pin a changing residential IP — requests then fail with
   `ipRefererBlocked`.
4. Export the key: `export VIDEO_SEARCH_DATAAPI_KEY=...` (env only, never argv).

OAuth is the default whenever a `save-youtube-playlist` token exists, so no
environment variable is required: run that skill's `save_playlist.py auth` once
(token stored under `SAVE_YT_CONFIG`, default `/data/save-youtube-playlist`)
and discovery/verification select OAuth automatically. Set
`VIDEO_SEARCH_DATAAPI_AUTH=auto` or `key` to force the API key instead, or `off`
to disable the API.

### Discovery

`--dataapi` (default on) is additive: yt-dlp, page, web, and (unless disabled) RSS
discovery still run, and Data API hints merge fill-only at lowest priority (they never
overwrite another source). `--dataapi-channels` (default on) adds channel uploads from
`channels.list`/`playlistItems.list` and replaces RSS; disable it to keep RSS.
`--no-dataapi` and `--no-dataapi-channels` opt out. `--no-ytdlp` skips yt-dlp
discovery. `--quota-out PATH` writes the ledger to `PATH.find.json`.

```bash
# Data API search + channel uploads are on by default
python3 scripts/yt_find.py --job job.json \
    --page-hits page-hits.txt --web-hits web-hits.txt --quota-out /tmp/quota

# opt out (keep RSS, run no Data API discovery)
python3 scripts/yt_find.py --job job.json \
    --no-dataapi --no-dataapi-channels
```

If credentials are absent, the `dataapi` summary is `skipped` with a remedy note and
the other sources continue; discovery has no strict mode. Search results are ordered
by date (`order=date`), which fixes the `ytsearchdate` fallback where the window was
not enforced at discovery.

### Verification

`yt_verify.py` defaults to `auto`: the Data API when a key/OAuth credential is usable, otherwise yt-dlp `-J`. Override with one of:

- `--fetcher dataapi` — use `videos.list`, strict (exit 3 if no usable credential).
- `--fetcher auto` — use the Data API when a key/token is usable, else fall back to
  yt-dlp.
- `--require-dataapi` — readable alias for `--fetcher dataapi`.
- `VIDEO_SEARCH_DATAAPI=1` — compatibility alias for the already-default `auto` fetcher.

`--quota-out PATH` writes the ledger to `PATH.verify.json`. Data API output is in
input order; yt-dlp keeps completion order.

```bash
python3 scripts/yt_verify.py --in candidates.jsonl \
    --after 2026-11-01 --before 2026-11-14 \
    --fetcher dataapi --quota-out /tmp/quota
```

Records from `videos.list` are marked `degraded: false` and carry
`sources: ["dataapi"]`. The two fetchers use separate cache origins, so a Data API
record is never served to a yt-dlp run. A partial result emits `ErrorRecord`s for the
missing IDs instead of dropping them, and per-record errors do not change the exit
code. The yt-dlp throttling knobs `VIDEO_SEARCH_REQUEST_INTERVAL` and
`VIDEO_SEARCH_BACKOFF_SCALE` do not apply in Data API mode. To roll back, use
`--fetcher ytdlp` (or `--no-cache`) and unset the credentials; no code change is
needed.

### Environment variables

| Variable | Default | Meaning |
|---|---|---|
| `VIDEO_SEARCH_DATAAPI_KEY` | unset | Public-read API key (sent as a header, never in the URL). |
| `VIDEO_SEARCH_DATAAPI` | unset | `1` is a compatibility alias; the verification fetcher already defaults to `auto`. |
| `VIDEO_SEARCH_DATAAPI_AUTH` | `oauth` if a token file exists, else `auto` | `oauth` (default with a token, no env needed), `auto` (key only; never OAuth), `key`, `off` (never use the API). |
| `SAVE_YT_CONFIG` | `/data/save-youtube-playlist` | Shared config dir for the OAuth token and client secret. |
| `VIDEO_SEARCH_DATAAPI_OAUTH_TOKEN` | `$SAVE_YT_CONFIG/token.json` | Explicit token-path override. |
| `VIDEO_SEARCH_DATAAPI_OAUTH_CLIENT` | `$SAVE_YT_CONFIG/client-secret.json` | Explicit client-secret-path override. |
| `VIDEO_SEARCH_SAFESEARCH` | `none` | `none`/`moderate`/`strict` for `search.list`. |
| `VIDEO_SEARCH_REGION` | unset | Optional `regionCode` for `search.list`; also drives `regionRestriction` checks during verification. |
| `VIDEO_SEARCH_RELEVANCE_LANG` | unset | Optional `relevanceLanguage` for `search.list`. |

### Quota and bounds

The default quota is **10,000 units/day**. `search.list` lives in a **separate
100-call/day** Search Queries bucket, which is usually the first limit at scale.
Costs: `videos.list` = 1 unit per call (≤ 50 IDs); `search.list` = 1 bucket call
(≤ 50 results); `channels.list`/`playlistItems.list` = 1 unit per call (≤ 50 items).
**Every attempt counts, including non-2xx responses, and retries consume quota** — a
429 that later succeeds still spent two calls.

Search calls per job ≈ `Σ_queries ceil(pages)`, at least 1 per query. With the
default 8 queries and `max_per_query=40` (one page/query) that is 8 calls/job, so
about **12 search-only jobs/day**. Raising `max_per_query` to 200 makes each query up
to 4 pages (32 calls/job), i.e. about **3 jobs/day**. Retries add more.

A worked example (8 queries × 1 page, 150 survivors, 30 channels):

| Operation | Calls | Bucket |
|---|---|---|
| `search.list` 8 × 1 page | 8 | Search 8/100 |
| `channels.list` 30 (one ≤50-ID call) | 1 | main 1/10,000 |
| `playlistItems.list` 30 × ~1 page | ~30 | main ~30/10,000 |
| `videos.list` 150 ÷ 50 | 3 | main 3/10,000 |

The same Google Cloud project is shared with `save-youtube-playlist`'s write calls
(~50 units each), so both draw on the same 10,000-unit pool. `--quota-out` writes one
ledger per phase (`PATH.find.json`, `PATH.verify.json`); `dataapi_quota` and
`dataapi_retry` JSON events on stderr report calls, retries, and bucket usage. On a
terminal `quotaExceeded`/`dailyLimitExceeded` the phase stops, emits `ErrorRecord`s
for the remainder, and names the exhausted bucket (reset is midnight PT) rather than
retrying into the next day.

## Tests (fully offline)

From the skill root:

```bash
python3 -m unittest discover tests
node --test 'tests/*.mjs'
python3 tests/check_rules.py
```

- Unit tests replay `tests/fixtures/` via `tests/stub_ytdlp.py` (`YT_DLP` points at
  it) and never touch the network. `VIDEO_SEARCH_BACKOFF_SCALE=0` makes throttle
  tests instant. `VIDEO_SEARCH_BACKOFF_SCALE` (default 1.0) widens the retry and
  halving windows; `VIDEO_SEARCH_REQUEST_INTERVAL` (seconds, default 0 = off)
  spaces consecutive verification fetches.
- `check_rules.py` enforces the import allowlist, forbids bare/silent `except`, pins
  `playwright` to `1.65.1`, and verifies fixture sha256 against `MANIFEST.md`.
- The opt-in live smoke test reaches the network only when explicitly enabled:

  ```bash
  VIDEO_SEARCH_LIVE=1 python3 -m unittest tests.test_live
  ```

Editing the skill? Opencode loads skills once at startup — **restart opencode** after
changing `SKILL.md` (or `channels.txt`) for the new content to take effect.

## Next steps (refinement points)

These are known, intentional gaps, in rough priority order:

1. **`channels.txt` curation and pruning.** The feedback loop (suggestions → review →
   merge) exists; add pruning of channels repeatedly selected with zero matches.
2. **Ranking weights.** Keep the score in one pure function in `yt_rank.py`; make it
   tunable rather than editing arithmetic in place.
3. **Relevance scoring.** Stemming, TF-IDF, or embeddings would improve borderline
   matches (e.g. a creator tangential to the topic). v1's gate is deliberately a
   transparent term count.
4. **YouTube Data API v3 tuning.** Data API mode now covers discovery
   (`--dataapi`, `--dataapi-channels`) and verification (`--fetcher dataapi`); the
   next step is tuning quota use — smaller query sets, channel-list caching, and
   deciding whether relevance-ordered search pages are worth a second bucket call.
5. **Second-source verification.** Cross-check `upload_date` / `view_count` against a
   second source to catch metadata drift.
6. **Promote proven page extractions.** When an agent-adapted `eval` expression works
   repeatedly, fold it into `snippets/yt_results.js` and capture a new fixture.
7. **Download extension.** A separate consumer of `report.json`; downloading is out
   of scope for this skill.

## Troubleshooting

| Symptom | Cause | Remedy |
|---|---|---|
| `requires Python 3.10+; found …` (exit 3) | Too-old interpreter | Use `python3` (container provides 3.15) |
| `yt-dlp not found` (exit 3) | Not at `~/.local/bin`, not on `PATH` | Set `YT_DLP=/path/to/yt-dlp` or use `/usr/bin/yt-dlp` |
| `playwright not installed: shared skills/node_modules is missing` (exit 3) | Shared client package not mounted/deployed | Deploy `config/opencode/skills/node_modules` from `third_party/playwright` |
| `browserType.launch: Executable doesn't exist` | Local Chromium missing while `PLAYWRIGHT_WS_ENDPOINT` is unset | Set `PLAYWRIGHT_WS_ENDPOINT` to the browser WebSocket endpoint, or install Chromium for local dev |
| `No supported JavaScript runtime could be found` | No deno/node/bun resolved | Enable Bun (`/bin/bun`) or set `YT_DLP_JS_RUNTIME=bun:/bin/bun`; records stay `degraded` until fixed |
| Records all `degraded: true` | No JS runtime at verification time | Same as above; do not trust missing format data |
| `{"event":"throttle", …}` in `verify.stderr.log` | YouTube 429 / bot check | Expected: concurrency halves and retries with backoff; lower `--jobs` and re-run later if it persists |
| A query's page step yields 0 hits | Consent wall, bot check, or layout change | Dump `text` and `initial_data`, adapt the `click`/`eval`, retry **once**, then append `# failed: <reason>` |
| Source `status: "not_provided"` | Page/web hits flag omitted | Those steps are mandatory to attempt — pass `--page-hits` / `--web-hits` |
| Source `status: "skipped"` (RSS) | No channel tag matched the job terms | Add job-vocabulary tags/channels to `channels.txt`, or accept lower coverage |
| `filtered_irrelevant` looks too aggressive | Relevance gate too strict for niche jargon | Re-rank (no re-fetch) with `--min-term-hits 1`; add the missing vocabulary as queries |
| No Shorts in results | `--min-duration 60` default | Re-rank with `--min-duration 0` |
| `invalid channel line … preserved verbatim` | Bad ID/tag in `channels.txt` | Fix the line; IDs are `UC` + 22 chars, tags lowercase without `#` |
| `SERVICE_DISABLED` / `accessNotConfigured` | YouTube Data API v3 not enabled | Enable the API in Google Cloud Console; ensure billing if required |
| `keyInvalid` | Bad or rotated API key | Recreate the key; update `VIDEO_SEARCH_DATAAPI_KEY` |
| `ipRefererBlocked` | Key restricted to a different IP/referrer | Set the key's application to "None" or the current server IP |
| `quotaExceeded` / `dailyLimitExceeded` | Daily bucket exhausted | Wait for the midnight-PT reset; lower queries or `max_per_query` |
| `invalid_grant` | OAuth refresh token expired (Testing apps ~7 days) | Re-run `save_playlist.py auth`, or publish the OAuth app |
| Data API `status: "skipped"` in discovery | No credentials | Set `VIDEO_SEARCH_DATAAPI_KEY` or run OAuth auth; other sources continue |
| Data API `status: "skipped"` with `keyInvalid`/`SERVICE_DISABLED` | Credentials present but invalid | Fix the key or enable the API; discovery has no preflight and reports `skipped` after the first terminal auth error |
| `auto` chose yt-dlp with a warning | Present-but-invalid credentials, or `VIDEO_SEARCH_DATAAPI_AUTH=off` | Fix or remove the credentials, or unset `off`; read the warning |

For anything else, read the per-phase `*.stderr.log`; every phase reports its own
source status, throttle events, and error records rather than failing silently.
