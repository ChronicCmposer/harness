---
name: engineering-blog-trends
description: Use when asked to identify engineering trends, trending topics, or popular/recent articles across company engineering blogs (OpenAI, Anthropic, Meta, Google, NVIDIA, Alibaba, DeepSeek, Microsoft, Amazon, Apple, Hugging Face, Databricks, Together AI, Spotify, Netflix), or to build an engineering reading digest. Collects items RSS-first and falls back to the browser listing page with Playwright, then clusters recurring topics and ranks articles.
---

# engineering-blog-trends

Survey a curated registry of company engineering / AI-research blogs, keep the
articles inside a recency window, cluster what is trending across companies, and
rank the most notable articles. Items are collected **RSS first**; only sources
without a usable feed are loaded in a real browser (headless Playwright).

```
Trending topics                      Popular articles
- model — 26 articles · 9 companies  - **Title** — URL — YYYY-MM-DD — Company — summary
- agent — 20 articles · 7 companies  - ...
```

**Popularity is a proxy, not a metric.** Most engineering RSS feeds expose no
view/read counts, so ranking combines recency, an engineering-signal keyword set,
static source authority, and cross-company trend resonance. Never present the
score as a real popularity figure; say it is a recency/signal heuristic.

## Quick start

Run from the skill root:

```bash
cd /config/opencode/skills/engineering-blog-trends

# Last 30 days, all sources (RSS-first, Playwright fallback for no-feed blogs)
bun scripts/collect.mjs

# Shorter window, more articles
bun scripts/collect.mjs --days 14 --top-articles 25

# Only some companies
bun scripts/collect.mjs --sources openai,anthropic,meta,nvidia

# Structured output for further processing
bun scripts/collect.mjs --json --out /tmp/eng-trends.json

# RSS only — skip Anthropic, Alibaba, DeepSeek (no native feed)
bun scripts/collect.mjs --no-browser
```

Run with `bun` in the container (local development can also use `node`). Playwright
resolves from the shared `/config/opencode/skills/node_modules` package; no per-skill
install or `npm ci` is used. When `PLAYWRIGHT_WS_ENDPOINT` is set the browser
fallback connects with `chromium.connect(endpoint)`; otherwise it launches a local
headless Chromium. See **Troubleshooting** if the shared package or endpoint is
missing.

## Options

| Option | Default | Meaning |
| --- | --- | --- |
| `--days <n>` | `30` | Recency window in days. |
| `--sources <ids>` | all | Comma-separated source ids (see registry). |
| `--top-trends <n>` | `10` | Trending phrases to report. |
| `--top-articles <n>` | `40` | Articles in the popular list. |
| `--min-trend-count <n>` | `2` | Minimum distinct articles for a phrase to count as a trend. |
| `--concurrency <n>` | `5` | Sources fetched in parallel (browser fallback uses ≤3). |
| `--timeout <seconds>` | `25` | Per-fetch / per-navigation timeout. |
| `--sort <score\|date>` | `score` | Article order. |
| `--no-browser` | off | Never launch Playwright; skip sources with no working feed. |
| `--allow-undated` | off | Keep items whose date could not be parsed (browser fallback especially). |
| `--json` | off | Emit structured JSON instead of markdown. |
| `--out <path>` | stdout | Write output to a file. |
| `--help` | — | Show usage. |

Progress, per-source status counts, and failures go to **stderr**; only the
digest goes to stdout, so `bun scripts/collect.mjs > digest.md` stays clean.

Exit codes: `0` success, `2` bad arguments/source id, `3` degraded (any source
failed, or zero articles kept), `1` unexpected crash. `skipped` sources (e.g.
`--no-browser` on a feedless blog) do **not** trigger `3`.

## How it works

1. **RSS first (phase 1).** For every source with an `rssUrl`, the feed is
   fetched directly with `fetch` and parsed by a tolerant XML scanner (handles
   RSS `<item>` and Atom `<entry>`, CDATA, and feeds served as plain text). No
   browser is involved. This is fast and covers 12 of the 15 sources.
2. **Playwright fallback (phase 2).** A source needs the browser when it has no
   `rssUrl`, the fetch fails, or the feed yields zero items. The collector
   connects to `PLAYWRIGHT_WS_ENDPOINT` when set (otherwise launches headless
   Chromium locally) only if at least one such source exists, loads the `blogUrl`
   listing, and extracts article anchors (optionally constrained by
   `linkPattern`). Per-card dates come from `<time>`, JSON-LD, or a date-like
   string in the anchor/card text. If every feed succeeds, no browser is opened.
3. **Parse at the boundary.** Every candidate becomes a trusted item
   `{ title, url, date (ISO or null), description, company, sourceId, kind }`.
   URLs are canonicalised (tracking params stripped) and titles/descriptions are
   cleaned; card-scraper date kickers such as `NewsSeptember 9, 2026` are removed.
4. **Filter and dedupe.** Keep items within `--days` (slightly tolerant of
   timezone skew); undated items are dropped unless `--allow-undated`. Duplicates
   collapse by canonical URL.
5. **Trend detection.** Article titles are tokenised (lowercased, light `-s`
   folding) and turned into 1–3 word phrases with stopwords and company names
   removed. A phrase is a trend when it appears in at least `--min-trend-count`
   distinct articles. Trends are ranked by **cross-company reach first**, then
   article count, then phrase specificity; a shorter phrase is dropped when a
   longer one with the same coverage already covers it. This is why "model" and
   "agent" (spread across many companies) outrank a single-vendor word.
6. **Rank articles.** `score = authority*5 + recency + signal-keyword hits +
   trend boost`. `authority` is a static 1–5 prior per source; `signal` counts
   engineering terms (inference, training, scaling, benchmark, agent, latency,
   quantization, …); `trend boost` rewards articles matching detected trends.
   `--sort date` gives a neutral chronological list.

## Source coverage

15 sources. Required seven first, then eight related companies.

| id | Company | Blog (browser) | Feed |
| --- | --- | --- | --- |
| `openai` | OpenAI | https://openai.com/news/engineering/ | RSS ✓ |
| `anthropic` | Anthropic | https://www.anthropic.com/engineering | browser |
| `meta` | Meta | https://engineering.fb.com/ | RSS ✓ |
| `google` | Google | https://research.google/blog/ | RSS ✓ |
| `nvidia` | NVIDIA | https://developer.nvidia.com/blog/ | RSS ✓ |
| `alibaba` | Alibaba (Cloud) | https://www.alibabacloud.com/blog | browser |
| `deepseek` | DeepSeek | https://www.deepseek.com/en/news/ | browser |
| `microsoft-research` | Microsoft | https://www.microsoft.com/en-us/research/blog/ | RSS ✓ |
| `amazon-science` | Amazon | https://www.amazon.science/blog | RSS ✓ |
| `apple-ml` | Apple | https://machinelearning.apple.com/ | RSS ✓ |
| `huggingface` | Hugging Face | https://huggingface.co/blog | RSS ✓ |
| `databricks` | Databricks | https://www.databricks.com/blog | RSS ✓ |
| `together-ai` | Together AI | https://www.together.ai/blog | RSS ✓ |
| `spotify` | Spotify | https://engineering.atspotify.com/ | RSS ✓ |
| `netflix` | Netflix | https://netflixtechblog.com/ | RSS ✓ |

Anthropic, Alibaba Cloud, and DeepSeek publish no native feed, so they are always
browser-sourced. Their listing pages are scraped, not a feed; titles may include
extra card text and some items may be undated (use `--allow-undated` for those).

## Extending the registry

Edit `scripts/sources.mjs`. Minimal feed-backed entry:

```js
{
  id: "my-blog",
  name: "My Engineering Blog",
  company: "My Co",
  blogUrl: "https://example.com/blog",
  rssUrl: "https://example.com/feed.xml",   // or null to force browser
  authority: 3,                              // 1-5 static prior
}
```

Browser-only entry: set `rssUrl: null` and add a `linkPattern` (JS-regex string
matched on the absolute URL) to keep navigation anchors out:

```js
{
  id: "my-blog", name: "My Blog", company: "My Co",
  blogUrl: "https://example.com/blog", rssUrl: null,
  linkPattern: "example\\.com/blog/[^/?#]+", authority: 2,
}
```

Verify a single source after editing:

```bash
bun scripts/collect.mjs --sources my-blog --days 60 --allow-undated
```

## Reporting guidance

When you present results to the user:

- Lead with the **trending topics** (they are cross-company signal), then the
  ranked articles. Cite the article URL and date for each item.
- State the window and generated time (both are in the output header / JSON).
- Say explicitly that **popularity is a recency/signal/trend heuristic** unless
  real engagement metrics were obtained elsewhere.
- If stderr shows `failed:` sources or the summary shows `skipped`, disclose it
  (e.g. "Anthropic/Alibaba/DeepSeek were skipped because `--no-browser` was set").
- Never invent a title, date, or description. Missing values render as
  `undated` / `No description.` — leave them that way.

## Troubleshooting

- **`playwright is not available`** — the collector tries `import("playwright")`,
  which resolves upward to the shared `/config/opencode/skills/node_modules`
  package. There is no per-skill install or `npm ci`; redeploy the shared package
  if it is missing.
- **Chromium executable missing** — this only affects the local-launch fallback
  when `PLAYWRIGHT_WS_ENDPOINT` is unset. In the container set
  `PLAYWRIGHT_WS_ENDPOINT` to the browser WebSocket endpoint, or run with
  `--no-browser`.
- **A browser source yields 0 items** — the listing layout may have changed or
  the links need JavaScript. Re-check `blogUrl` in a browser; adjust the source's
  `linkPattern`. Sites may also bot-wall headless Chromium — lower
  `--concurrency`, or accept the source as skipped.
- **Trends look too generic** (e.g. one very common word) — raise
  `--min-trend-count`, or shorten `--days`. Trend detection intentionally favours
  phrases that recur across multiple companies.
- **Everything is `undated`** — the listing carries no parseable date. Use
  `--allow-undated` to include those items, or rely on the RSS-backed sources.

## Verification checklist

Before reporting, confirm:

- Every article bullet has title, URL, date (or explicit `undated`), company, and
  description (or explicit "No description.").
- All dates fall inside the requested window.
- Trends show a plausible article count and company count; examples resolve to
  real URLs from the list.
- The stderr summary's RSS/browser/failed/skipped counts match what you report.
- No title is a navigation label, category string, or bot-check page.

## Notes

- The skill only reads public pages; respect each site's terms and robots policy.
  It does not download PDFs, bypass paywalls, or store credentials.
- After adding or editing the skill, **restart opencode** so its skill loader
  registers `engineering-blog-trends`.
