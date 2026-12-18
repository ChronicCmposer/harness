---
name: dnn-latest
description: Use when the user asks for the latest developments in deep neural network (DNN) research, recent deep learning / ML papers, a research digest for the last 2 weeks, or a ranked list of new AI research articles. Collects and ranks recent items from arXiv, Hugging Face Daily Papers, Papers with Code, lab blogs, and technical newsletters using Playwright.
---

# dnn-latest

Collect recent deep-neural-network research from a curated registry of sources,
filter it to a recency window, rank it by an importance heuristic, and print a
markdown bullet list in the form:

```
- **Title** — URL — YYYY-MM-DD — brief description
```

The registry mixes RSS feeds, HTML listing pages, and sitemaps. Playwright
(headless Chromium) loads every source, so JavaScript-rendered listings and
feeds served as plain text both work. Nothing is fabricated: if a date or
description cannot be found, the item is dated `undated` or the description is
omitted rather than invented.

## Quick start

Run from the skill root:

```bash
cd /config/opencode/skills/dnn-latest

# Last 14 days, all sources, markdown to stdout
bun scripts/collect.mjs

# Tighten the window / limit output
bun scripts/collect.mjs --days 7 --max-per-source 8

# Only certain sources
bun scripts/collect.mjs --sources arxiv-cs-lg,hf-daily-papers,import-ai

# Structured output for further processing
bun scripts/collect.mjs --json --out /tmp/dnn-latest.json
```

Run with `bun` in the container (local development can also use `node`). Playwright
resolves from the shared `/config/opencode/skills/node_modules` package. When
`PLAYWRIGHT_WS_ENDPOINT` is set the collector connects with
`chromium.connect(endpoint)`; otherwise it launches a local headless Chromium. If
the shared package or browser endpoint is missing, see **Troubleshooting**.

## Options

| Option | Default | Meaning |
| --- | --- | --- |
| `--days <n>` | `14` | Recency window in days. |
| `--sources <ids>` | all | Comma-separated source ids (see registry). |
| `--max-per-source <n>` | `20` | Cap kept items per source after ranking. |
| `--enrich-limit <n>` | `12` | Max article pages fetched per source to recover missing dates/descriptions. |
| `--concurrency <n>` | `4` | Sources fetched in parallel. |
| `--timeout <seconds>` | `30` | Per-source navigation timeout. |
| `--settle <ms>` | `1200` | Extra wait after DOM ready for JS-heavy pages. |
| `--sort <score\|date>` | `score` | Rank by importance heuristic or purely by date. |
| `--allow-undated` | off | Keep items whose date could not be parsed. |
| `--json` | off | Emit structured JSON instead of markdown. |
| `--out <path>` | stdout | Write output to a file. |
| `--help` | — | Show usage. |

Progress and source failures go to stderr; only the digest goes to stdout, so
`bun scripts/collect.mjs > digest.md` stays clean.

## How it works

1. **Registry** — `scripts/sources.mjs` lists each source with a `kind`:
   - `rss`: parse `<item>` / `<entry>` nodes (including re-parsing feeds served
     as `text/plain`).
   - `html`: collect headline anchors, optionally filtered by `linkPattern`,
     then read `<time>`, visible date text, or JSON-LD next to the link.
   - `sitemap`: read `<loc>` + `<lastmod>` pairs, optionally rewriting a broken
     host (`rewriteHost`). Used where listing pages carry no dates.
2. **Parse at the boundary** — every candidate becomes a trusted item
   `{ title, url, date (ISO or null), description, source }`. URLs are
   canonicalised, tracking parameters removed, titles/descriptions cleaned.
3. **Enrich** — sources flagged `enrich: true` have up to `--enrich-limit`
   article pages fetched to recover a missing date or description from
   `article:published_time`, JSON-LD `datePublished`, `<time>`, or the first
   substantial paragraph. Bot-check pages are rejected as titles.
4. **Filter** — keep items within `--days` (slightly tolerant of timezone
   skew); undated items are dropped unless `--allow-undated`.
5. **Rank** — importance score:
   `authority * 10 + category weight + recency + keyword signal`, where
   recency peaks for brand-new items and keyword signal counts research terms
   such as "state of the art", "benchmark", "reasoning", "interpretability",
   "scaling law", "open-source", "agent". Dedupe is by arXiv id when present,
   otherwise by canonical URL.
6. **Render** — flat markdown list sorted by score (then date), or JSON.

The score is a triage heuristic, not a claim of scientific significance. Use
`--sort date` for a neutral chronological list.

## Source coverage

The registry covers 34 sources across five categories. Defaults weight
preprints and paper-discovery highest.

- **Preprints** — `arxiv-cs-lg`, `arxiv-cs-cv`, `arxiv-cs-cl`, `arxiv-cs-ai`
- **Paper discovery** — `hf-daily-papers`, `paperswithcode`
- **Labs** — `openai`, `anthropic`, `deepmind`, `google-research`, `meta-ai`,
  `microsoft-research`, `nvidia-blog`, `apple-ml`, `amazon-science`,
  `allenai`, `eleutherai`, `bair`, `mit-news-ai`, `stanford-hai`,
  `huggingface-blog`
- **Newsletters / researcher blogs** — `import-ai`, `interconnects`,
  `ahead-of-ai`, `the-batch`, `latent-space`, `last-week-in-ai`,
  `ai-snake-oil`, `the-sequence`, `lilian-weng`, `sebastian-ruder`,
  `jay-alammar`, `karpathy`
- **Community** — `hacker-news-ml`

Not included by default because they are not reliably machine-readable:
X/Twitter, podcasts (Latent Space's audio), YouTube, email-only newsletters,
Reddit (bot-walled), OpenReview's JS app, and the archived Distill site. Add an
adapter if a real feed or listing appears.

## Extending the registry

Edit `scripts/sources.mjs`. Minimal RSS entry:

```js
{
  id: "my-blog",
  name: "My Research Blog",
  category: "labs",      // preprints | paper-discovery | labs | newsletters | community
  kind: "rss",
  url: "https://example.com/feed.xml",
  authority: 3,          // 1-5 static prior
}
```

HTML listing entry: add `linkPattern` (regex string on the absolute URL) and
optional `enrich: true`. Sitemap entry: add `linkPattern`, `titleFromSlug: true`,
and `enrich: true`; use `rewriteHost` if the sitemap contains wrong hosts.
Per-source overrides: `enrichLimit`, `fallbackDate: "today"`.

After editing, verify with a targeted run:

```bash
bun scripts/collect.mjs --sources my-blog --days 14 --max-per-source 5
```

## Troubleshooting

- **`playwright is not available`** — the collector tries `import("playwright")`,
  which resolves upward to the shared `/config/opencode/skills/node_modules`
  package. There is no per-skill install or `npm ci`; redeploy the shared package
  if it is missing.
- **Chromium executable missing** — this only affects the local-launch fallback
  when `PLAYWRIGHT_WS_ENDPOINT` is unset. In the container set
  `PLAYWRIGHT_WS_ENDPOINT` to the browser WebSocket endpoint.
- **A source fails or returns 0** — stderr names failed sources. A `0` is often
  correct (nothing published in the window). Check the source manually if
  suspicious; bot walls and layout changes are the usual causes.
- **Dates missing on an HTML source** — add `enrich: true` so article pages are
  visited, or switch the source to its sitemap.
- **Bot-check titles such as "Security verification"** — the enrich step
  rejects these, but a host may block headless Chromium entirely; lower
  `--concurrency` or remove that source.

## Verification checklist

Before reporting results, confirm the output:

- Every bullet has **Title**, URL, date, and description (or an explicit
  `undated` / omitted description).
- All dates fall inside the requested window.
- The list is sorted by the chosen order (default importance descending).
- Items are deduplicated (same arXiv id or URL appears once).
- No title or description is a bot-check page, navigation label, or category
  string.

## Notes

- The skill only reads public pages; respect each site's terms and robots
  policy. It does not download PDFs, bypass paywalls, or store credentials.
- After adding the skill, restart opencode so its skill loader registers
  `dnn-latest`.
