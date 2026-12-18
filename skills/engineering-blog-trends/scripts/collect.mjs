#!/usr/bin/env bun
// Identify engineering trends and popular articles across a registry of
// company engineering blogs.
//
// Strategy: RSS first (fast, dependency-free fetch + tolerant XML parse), then
// fall back to loading the browser listing page with headless Playwright when a
// source has no feed, the fetch fails, or the feed yields no items. When every
// feed succeeds, no browser is launched at all.
//
// Usage:
//   bun scripts/collect.mjs [options]
//
// Options:
//   --days <n>            Recency window in days (default 30)
//   --sources <ids>       Comma-separated source ids (default: all)
//   --top-trends <n>      Trending phrases to report (default 10)
//   --top-articles <n>    Articles to report (default 40)
//   --min-trend-count <n> Min distinct articles for a trend (default 2)
//   --concurrency <n>     Sources fetched in parallel (default 5)
//   --timeout <seconds>   Per-request / navigation timeout (default 25)
//   --sort <score|date>   Article order (default score)
//   --no-browser          Never launch Playwright (RSS-only; skips no-feed sources)
//   --allow-undated       Keep items whose date could not be parsed
//   --json                Emit structured JSON instead of markdown
//   --out <path>          Write output to a file instead of stdout
//   --help                Show this help

import { writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { SOURCES, findSources } from "./sources.mjs";

const PLAYWRIGHT_CANDIDATES = ["playwright"];
const PLAYWRIGHT_WS_ENDPOINT = process.env.PLAYWRIGHT_WS_ENDPOINT?.trim() || null;

const USER_AGENT =
  "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120 Safari/537.36";

const DAY_MS = 86_400_000;

const RELATIVE_UNIT_MS = {
  minute: 60_000,
  hour: 3_600_000,
  day: 86_400_000,
  week: 604_800_000,
  month: 2_592_000_000,
};

// Words that carry no topical signal on their own. Kept intentionally broad so
// trend phrases are about subject matter, not headline filler.
const STOPWORDS = new Set(
  `a an the and or but if then than that this these those to of in on at by for with from as is are was were be been being it its
  we you they he she i our your their his her them us me my mine ours yours theirs
  how what why when where which who whom whose will would can could should may might must do does did done doing have has had
  not no yes also just only very more most less least much many few some any all each every both either neither other another
  into onto over under about above below between through during before after again further once here there when while
  new now today week month year day time first next last via vs versus using use used make makes made get gets got give gives
  introducing announce announces announced launching launch launches released release releases unveil unveils show shows
  part parts series blog post posts read more here towards toward one two three build building built create creating
  engineering engineers team teams work works working inside deep dive guide tutorial explained explainer update updates
  technical technology tech developer developers development product products platform company companies data system systems`
    .split(/\s+/)
    .filter(Boolean),
);

// Signal terms boost engineering-flavoured articles in the popularity proxy.
const SIGNAL_TERMS = [
  "state of the art",
  "sota",
  "breakthrough",
  "open-source",
  "open source",
  "scaling law",
  "benchmark",
  "architecture",
  "interpretability",
  "reasoning",
  "multimodal",
  "agent",
  "agentic",
  "inference",
  "training",
  "fine-tuning",
  "post-training",
  "reinforcement learning",
  "alignment",
  "efficient",
  "quantization",
  "distillation",
  "latency",
  "throughput",
  "performance",
  "security",
  "reliability",
  "observability",
  "kubernetes",
  "database",
  "distributed",
  "gpu",
  "cache",
  "compiler",
  "vector search",
  "retrieval",
  "model",
  "dataset",
];

const HELP_TEXT = `
Identify engineering-blog trends and popular articles (RSS-first, Playwright fallback).

  bun scripts/collect.mjs [options]

  --days <n>            Recency window in days (default 30)
  --sources <ids>       Comma-separated source ids (default: all)
  --top-trends <n>      Trending phrases to report (default 10)
  --top-articles <n>    Articles to report (default 40)
  --min-trend-count <n> Min distinct articles for a trend (default 2)
  --concurrency <n>     Sources fetched in parallel (default 5)
  --timeout <seconds>   Per-request / navigation timeout (default 25)
  --sort <score|date>   Article order (default score)
  --no-browser          Never launch Playwright (RSS-only)
  --allow-undated       Keep items whose date could not be parsed
  --json                Emit structured JSON instead of markdown
  --out <path>          Write output to a file instead of stdout
  --help                Show this help
`;

// ---------------------------------------------------------------------------
// Boundary parsing: every value that enters the item model is parsed once.
// ---------------------------------------------------------------------------

function fail(message) {
  throw new Error(message);
}

function positiveInt(raw, fallback, label) {
  if (raw === undefined) return fallback;
  const value = Number(raw);
  if (!Number.isFinite(value) || value <= 0 || !Number.isInteger(value)) {
    fail(`${label} must be a positive integer, got ${JSON.stringify(raw)}`);
  }
  return value;
}

function parseOptions(argv) {
  const { values } = parseArgs({
    args: argv,
    options: {
      days: { type: "string" },
      sources: { type: "string" },
      "top-trends": { type: "string" },
      "top-articles": { type: "string" },
      "min-trend-count": { type: "string" },
      concurrency: { type: "string" },
      timeout: { type: "string" },
      sort: { type: "string" },
      "no-browser": { type: "boolean" },
      "allow-undated": { type: "boolean" },
      json: { type: "boolean" },
      out: { type: "string" },
      help: { type: "boolean" },
    },
    allowPositionals: false,
  });

  if (values.help) {
    process.stdout.write(HELP_TEXT, () => process.exit(0));
    return null;
  }

  const sort = values.sort ?? "score";
  if (sort !== "score" && sort !== "date") {
    fail(`--sort must be "score" or "date", got ${JSON.stringify(sort)}`);
  }

  return {
    days: positiveInt(values.days, 30, "--days"),
    sourceIds: (values.sources ?? "")
      .split(",")
      .map((id) => id.trim())
      .filter(Boolean),
    topTrends: positiveInt(values["top-trends"], 10, "--top-trends"),
    topArticles: positiveInt(values["top-articles"], 40, "--top-articles"),
    minTrendCount: positiveInt(values["min-trend-count"], 2, "--min-trend-count"),
    concurrency: positiveInt(values.concurrency, 5, "--concurrency"),
    timeoutMs: positiveInt(values.timeout, 25, "--timeout") * 1000,
    sort,
    noBrowser: Boolean(values["no-browser"]),
    allowUndated: Boolean(values["allow-undated"]),
    json: Boolean(values.json),
    out: values.out ?? null,
  };
}

function toIsoDate(date) {
  if (!(date instanceof Date) || Number.isNaN(date.getTime())) return null;
  return date.toISOString().slice(0, 10);
}

function parseRelativeDate(text, now) {
  const match = text.match(/(\d+)\s*(minute|hour|day|week|month)s?\s+ago/i);
  if (!match) return null;
  const amount = Number(match[1]);
  return toIsoDate(new Date(now - amount * RELATIVE_UNIT_MS[match[2].toLowerCase()]));
}

function parseDate(raw, now) {
  if (typeof raw !== "string") return null;
  const text = raw.trim();
  if (text === "") return null;
  const relative = parseRelativeDate(text, now);
  if (relative) return relative;
  if (/^yesterday$/i.test(text)) return toIsoDate(new Date(now - RELATIVE_UNIT_MS.day));
  if (/^today$/i.test(text)) return toIsoDate(new Date(now));
  const parsed = Date.parse(text);
  return Number.isNaN(parsed) ? null : toIsoDate(new Date(parsed));
}

const NAMED_ENTITIES = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };

function decodeEntities(text) {
  return text
    .replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1")
    .replace(/&#x([0-9a-f]+);/gi, (match, hex) => safeCodePoint(Number.parseInt(hex, 16), match))
    .replace(/&#(\d+);/g, (match, dec) => safeCodePoint(Number.parseInt(dec, 10), match))
    .replace(/&(amp|lt|gt|quot|apos|nbsp);/gi, (match, name) => NAMED_ENTITIES[name.toLowerCase()]);
}

function safeCodePoint(code, fallback) {
  if (!Number.isFinite(code) || code < 0 || code > 0x10ffff) return fallback;
  try {
    return String.fromCodePoint(code);
  } catch {
    return fallback;
  }
}

function cleanText(value, maxLength) {
  if (typeof value !== "string") return "";
  const text = decodeEntities(value)
    .replace(/<[^>]*>/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (text.length <= maxLength) return text;
  return `${text.slice(0, maxLength - 1).replace(/\s+\S*$/, "")}…`;
}

function canonicalUrl(raw, base) {
  if (typeof raw !== "string" || raw.trim() === "") return null;
  let url;
  try {
    url = new URL(raw, base);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return null;
  url.hash = "";
  for (const key of [...url.searchParams.keys()]) {
    if (/^(utm_|fbclid$|gclid$|source$)/i.test(key)) url.searchParams.delete(key);
  }
  return url.toString();
}

// ---------------------------------------------------------------------------
// RSS parsing (fetch + tolerant XML scan)
// ---------------------------------------------------------------------------

function firstTag(block, names) {
  for (const name of names) {
    const pattern = new RegExp(`<${name}(?:\\s[^>]*)?>([\\s\\S]*?)</${name}>`, "i");
    const match = block.match(pattern);
    if (match) return match[1];
  }
  return "";
}

function attribute(attrs, name) {
  const match = attrs.match(new RegExp(`\\b${name}\\s*=\\s*["']([^"']*)["']`, "i"));
  return match ? match[1] : "";
}

function extractFeedLink(block) {
  for (const match of block.matchAll(/<link\b([^>]*)>/gi)) {
    const href = attribute(match[1], "href");
    if (href === "") continue;
    const rel = attribute(match[1], "rel");
    if (rel === "" || /alternate/i.test(rel)) return href;
  }
  const textLink = firstTag(block, ["link"]);
  if (textLink !== "") return textLink;
  return firstTag(block, ["guid", "id"]);
}

function parseFeed(xml, baseUrl) {
  const blocks = [...xml.matchAll(/<(item|entry)\b[^>]*>([\s\S]*?)<\/\1>/gi)].map((m) => m[2]);
  return blocks
    .map((block) => ({
      title: firstTag(block, ["title"]),
      url: extractFeedLink(block),
      dateRaw: firstTag(block, ["pubDate", "published", "updated", "dc:date", "date"]),
      description: firstTag(block, ["content:encoded", "description", "summary", "content"]),
    }))
    .filter((raw) => raw.title !== "" && raw.url !== "");
}

async function fetchFeed(url, timeoutMs) {
  const response = await fetch(url, {
    redirect: "follow",
    signal: AbortSignal.timeout(timeoutMs),
    headers: { "user-agent": USER_AGENT, accept: "application/rss+xml, application/atom+xml, application/xml, text/xml, */*" },
  });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  const xml = await response.text();
  const items = parseFeed(xml, url);
  if (items.length === 0) throw new Error("feed contained no items");
  return items;
}

// ---------------------------------------------------------------------------
// Browser fallback (Playwright listing scrape)
// ---------------------------------------------------------------------------

async function loadPlaywright() {
  let lastError;
  for (const specifier of PLAYWRIGHT_CANDIDATES) {
    try {
      return await import(specifier);
    } catch (error) {
      lastError = error;
    }
  }
  fail(
    `playwright is not available (${lastError?.message ?? "unknown error"}); ` +
      "install the shared skills/node_modules package or use --no-browser.",
  );
}

async function launchChromium(playwright) {
  if (PLAYWRIGHT_WS_ENDPOINT) return playwright.chromium.connect(PLAYWRIGHT_WS_ENDPOINT);
  return playwright.chromium.launch({ headless: true });
}

async function extractHtmlListing(page, source) {
  return page.evaluate(
    ({ linkPattern, limit }) => {
      const pattern = linkPattern ? new RegExp(linkPattern) : null;

      const jsonLdDates = new Map();
      for (const script of document.querySelectorAll('script[type="application/ld+json"]')) {
        let data;
        try {
          data = JSON.parse(script.textContent);
        } catch {
          continue;
        }
        for (const node of (Array.isArray(data) ? data : [data]).flatMap(flattenGraph)) {
          const url = node.url ?? node.mainEntityOfPage?.["@id"] ?? node["@id"];
          const date = node.datePublished ?? node.dateCreated ?? node.dateModified;
          if (typeof url === "string" && typeof date === "string") jsonLdDates.set(url, date);
        }
      }

      const byUrl = new Map();
      for (const anchor of document.querySelectorAll("a[href]")) {
        let url;
        try {
          url = new URL(anchor.getAttribute("href"), location.href);
        } catch {
          continue;
        }
        if (url.protocol !== "http:" && url.protocol !== "https:") continue;
        if (url.host !== location.host) continue;
        url.hash = "";
        if (pattern && !pattern.test(url.href)) continue;
        if (!pattern && isNavigationLike(url)) continue;

        const container = anchor.closest("article, li, section, div") ?? anchor.parentElement;
        const headingText = (container?.querySelector("h1, h2, h3, h4")?.textContent ?? "")
          .replace(/\s+/g, " ")
          .trim();
        const anchorText = (anchor.textContent || anchor.getAttribute("title") || "")
          .replace(/\s+/g, " ")
          .trim();
        // Prefer the anchor's own text (specific to this card). Only fall back
        // to a nearby heading when the anchor is just an image/icon.
        const title = anchorText.length >= 15 ? anchorText : headingText;
        if (title.length < 15) continue;

        const timeNode = container?.querySelector("time");
        const containerText = (container?.textContent ?? "").replace(/\s+/g, " ").trim();
        const dateRaw =
          timeNode?.getAttribute("datetime") ||
          timeNode?.textContent ||
          extractDateLike(anchorText) ||
          extractDateLike(containerText) ||
          jsonLdDates.get(url.href) ||
          "";
        const description = container?.querySelector("p")?.textContent ?? "";

        const existing = byUrl.get(url.href);
        if (existing === undefined) {
          byUrl.set(url.href, { title, url: url.href, dateRaw, description });
          if (byUrl.size >= limit) break;
          continue;
        }
        // A later anchor for the same article may be richer (e.g. the card
        // body rather than its thumbnail); merge in the missing pieces.
        if (existing.dateRaw === "" && dateRaw !== "") existing.dateRaw = dateRaw;
        if (existing.description === "" && description !== "") existing.description = description;
        if (title.length > existing.title.length && title.length <= 220) existing.title = title;
      }
      return [...byUrl.values()];

      function flattenGraph(node) {
        if (!node || typeof node !== "object") return [];
        const graph = Array.isArray(node["@graph"]) ? node["@graph"] : [];
        return [node, ...graph];
      }

      function isNavigationLike(url) {
        const path = url.pathname.toLowerCase();
        return /\/(tag|tags|category|categories|author|authors|page|search|about|contact|privacy|terms|login|signup|subscribe|feed|rss|careers?)(\/|$)/.test(
          path,
        );
      }

      function extractDateLike(text) {
        const patterns = [
          /\b\d{4}-\d{2}-\d{2}\b/,
          /[A-Z][a-z]{2,8}\s+\d{1,2},\s+\d{4}/,
          /\b\d{1,2}\s+[A-Z][a-z]{2,8}\s+\d{4}\b/,
          /\b\d+\s+(?:minute|hour|day|week|month)s?\s+ago\b/i,
          /\b(?:yesterday|today)\b/i,
        ];
        for (const pattern of patterns) {
          const match = text.match(pattern);
          if (match) return match[0];
        }
        return "";
      }
    },
    { linkPattern: source.linkPattern ?? null, limit: 60 },
  );
}

async function scrapeListing(browser, source, options) {
  const context = await browser.newContext({ bypassCSP: true });
  const page = await context.newPage();
  try {
    page.setDefaultNavigationTimeout(options.timeoutMs);
    await page.goto(source.blogUrl, { waitUntil: "domcontentloaded", timeout: options.timeoutMs });
    await page.waitForLoadState("networkidle", { timeout: Math.min(6000, options.timeoutMs) }).catch(() => {});
    await page.waitForTimeout(800);
    return await extractHtmlListing(page, source);
  } finally {
    await context.close().catch(() => {});
  }
}

// ---------------------------------------------------------------------------
// Item model and collection
// ---------------------------------------------------------------------------

function cleanTitle(raw) {
  const text = cleanText(raw, 200);
  // Card scrapers sometimes glue a "News<Month Day, Year>" kicker onto the
  // headline; strip it when the remainder is still a usable title.
  const stripped = text.replace(/^(?:News|Blog|Article|Post)?\s*[A-Z][a-z]{2,8}\s+\d{1,2},\s+\d{4}\s*/, "").trim();
  return stripped.length >= 15 ? stripped : text;
}

function buildItem(raw, source, now, kind) {
  return {
    title: cleanTitle(raw.title),
    url: canonicalUrl(raw.url, source.blogUrl),
    date: parseDate(raw.dateRaw, now),
    description: cleanText(raw.description, 240),
    company: source.company,
    sourceId: source.id,
    sourceName: source.name,
    authority: source.authority,
    kind,
  };
}

function isUsableItem(item) {
  return item.title !== "" && item.url !== null;
}

function withinWindow(item, days, now, allowUndated) {
  if (item.date === null) return allowUndated;
  const ageDays = (now - Date.parse(item.date)) / DAY_MS;
  return ageDays >= -2 && ageDays <= days;
}

async function mapPool(items, limit, worker) {
  const results = new Array(items.length);
  let nextIndex = 0;
  async function run() {
    while (nextIndex < items.length) {
      const index = nextIndex;
      nextIndex += 1;
      results[index] = await worker(items[index], index);
    }
  }
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, run));
  return results;
}

async function collectRss(source, options, now) {
  if (source.rssUrl === null) return { source, items: [], kind: "missing", error: null };
  try {
    const raw = await fetchFeed(source.rssUrl, options.timeoutMs);
    const items = raw
      .map((entry) => buildItem(entry, source, now, "rss"))
      .filter(isUsableItem);
    return { source, items, kind: "rss", error: null };
  } catch (error) {
    return { source, items: [], kind: "missing", error: String(error?.message ?? error) };
  }
}

// ---------------------------------------------------------------------------
// Trend detection
// ---------------------------------------------------------------------------

function stem(word) {
  if (word.length >= 4 && word.endsWith("s") && !word.endsWith("ss")) return word.slice(0, -1);
  return word;
}

function titleTokens(title) {
  return title
    .toLowerCase()
    .replace(/https?:\/\/\S+/g, " ")
    .replace(/[^a-z0-9+#.]+/g, " ")
    .split(/\s+/)
    .map((token) => token.replace(/^[^a-z0-9]+|[^a-z0-9]+$/g, ""))
    .filter((token) => token.length >= 2)
    .map(stem);
}

function phraseCandidates(tokens, blocked) {
  const phrases = new Set();
  for (let size = 1; size <= 3; size += 1) {
    for (let start = 0; start + size <= tokens.length; start += 1) {
      const gram = tokens.slice(start, start + size);
      if (gram.some((token) => STOPWORDS.has(token) || blocked.has(token))) continue;
      if (size === 1 && (gram[0].length < 4 || /^\d+$/.test(gram[0]))) continue;
      phrases.add(gram.join(" "));
    }
  }
  return phrases;
}

// Company/name words that are generic domain vocabulary and must NOT be
// blocked, otherwise real trends such as "machine learning" or "cloud" vanish.
const GENERIC_NAME_TOKENS = new Set(
  `ai machine learning deep cloud science data research engineering tech technology
  news blog blogs lab labs developer developers platform product products system
  systems general applied face hugging`
    .split(/\s+/)
    .filter(Boolean),
);

function companyTokenSet() {
  const blocked = new Set(["blog", "blogs", "news", "engineering", "research", "tech"]);
  for (const source of SOURCES) {
    for (const token of titleTokens(`${source.company} ${source.name}`)) {
      if (!GENERIC_NAME_TOKENS.has(token)) blocked.add(token);
    }
  }
  return blocked;
}

function containsAll(superset, subset) {
  for (const value of subset) if (!superset.has(value)) return false;
  return true;
}

function detectTrends(items, minCount, topN) {
  const blocked = companyTokenSet();
  const stats = new Map();
  items.forEach((item, index) => {
    item._tokens = titleTokens(item.title);
    const phrases = phraseCandidates(item._tokens, blocked);
    item._phrases = phrases;
    for (const phrase of phrases) {
      if (!stats.has(phrase)) stats.set(phrase, { items: new Set(), companies: new Set() });
      const entry = stats.get(phrase);
      entry.items.add(index);
      entry.companies.add(item.company);
    }
  });

  const ranked = [...stats.entries()]
    .filter(([, entry]) => entry.items.size >= minCount)
    .map(([phrase, entry]) => ({
      phrase,
      words: phrase.split(" ").length,
      count: entry.items.size,
      companies: entry.companies.size,
      items: entry.items,
    }))
    // Cross-company reach first, then article count, then phrase specificity.
    .sort((a, b) => b.companies - a.companies || b.count - a.count || b.words - a.words);

  const kept = [];
  for (const candidate of ranked) {
    const dominated = kept.some(
      (other) =>
        other.words > candidate.words &&
        other.count >= candidate.count &&
        containsAll(other.items, candidate.items),
    );
    if (dominated) continue;
    kept.push(candidate);
    if (kept.length >= topN) break;
  }
  return kept;
}

function assignTrends(items, trends) {
  for (const item of items) {
    item.trends = trends
      .filter((trend) => item._phrases.has(trend.phrase))
      .map((trend) => trend.phrase)
      .slice(0, 4);
  }
}

// ---------------------------------------------------------------------------
// Ranking and rendering
// ---------------------------------------------------------------------------

function titleKey(title) {
  return title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

// Dedupe by canonical URL and by company-agnostic normalized title BEFORE any
// trend counting, so syndicated/duplicate entries cannot inflate trend counts or
// fake cross-company resonance.
function dedupeItems(items) {
  const seenUrls = new Set();
  const seenTitles = new Set();
  const unique = [];
  for (const item of items) {
    if (seenUrls.has(item.url)) continue;
    const key = titleKey(item.title);
    if (key !== "" && seenTitles.has(key)) continue;
    seenUrls.add(item.url);
    if (key !== "") seenTitles.add(key);
    unique.push(item);
  }
  return unique;
}

function scoreItem(item, days, now) {
  const ageDays = item.date === null ? days : Math.max(0, (now - Date.parse(item.date)) / DAY_MS);
  const recency = Math.max(0, days - ageDays) * 2;
  const haystack = `${item.title} ${item.description}`.toLowerCase();
  const signal = Math.min(12, SIGNAL_TERMS.filter((term) => haystack.includes(term)).length * 3);
  const trendBoost = Math.min(12, (item.trends?.length ?? 0) * 4);
  return Math.round((item.authority * 5 + recency + signal + trendBoost) * 10) / 10;
}

function compareItems(a, b, sort) {
  if (sort === "date") {
    if (a.date !== b.date) return a.date === null ? 1 : b.date === null ? -1 : b.date.localeCompare(a.date);
  } else if (b.score !== a.score) {
    return b.score - a.score;
  }
  if (a.date !== b.date) return a.date === null ? 1 : b.date === null ? -1 : b.date.localeCompare(a.date);
  return a.title.localeCompare(b.title);
}

function publicItem(item) {
  const { _tokens, _phrases, _index, ...rest } = item;
  return rest;
}

function renderMarkdown(articles, trends, allItems, options, generatedAt, companies) {
  const lines = [
    `# Engineering blog trends — last ${options.days} days`,
    "",
    `_Generated ${generatedAt} · ${articles.length} articles across ${companies} companies_`,
    "",
    "Popularity is a recency/signal/trend heuristic, not a view count (most RSS feeds expose none).",
    "",
    "## Trending topics",
    "",
  ];

  if (trends.length === 0) {
    lines.push("_No recurring topics crossed the frequency threshold for this window._", "");
  } else {
    for (const trend of trends) {
      const examples = [...trend.items]
        .slice(0, 3)
        .map((index) => allItems.find((item) => item._index === index))
        .filter(Boolean)
        .map((item) => `[${item.title}](${item.url})`)
        .join("; ");
      lines.push(
        `- **${trend.phrase}** — ${trend.count} articles · ${trend.companies} companies${examples ? ` — e.g. ${examples}` : ""}`,
      );
    }
    lines.push("");
  }

  lines.push("## Popular articles", "");
  if (articles.length === 0) {
    lines.push("_No articles found in the window._", "");
  } else {
    for (const item of articles) {
      const tags = item.trends && item.trends.length > 0 ? ` [trends: ${item.trends.join(", ")}]` : "";
      const description = item.description === "" ? "No description." : item.description;
      lines.push(
        `- **${item.title}** — ${item.url} — ${item.date ?? "undated"} — ${item.company} — ${description}${tags}`,
      );
    }
    lines.push("");
  }
  return `${lines.join("\n")}\n`;
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

async function run() {
  let options;
  try {
    options = parseOptions(process.argv.slice(2));
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 2;
    return;
  }
  if (options === null) return;

  let sources;
  try {
    sources = findSources(options.sourceIds);
  } catch (error) {
    process.stderr.write(`${error.message}\n`);
    process.exitCode = 2;
    return;
  }

  const now = Date.now();
  const statuses = [];

  // Phase 1: RSS-first for every source that has a feed.
  const rssResults = await mapPool(sources, options.concurrency, (source) =>
    collectRss(source, options, now),
  );

  const collected = [];
  const needBrowser = [];
  for (const result of rssResults) {
    if (result.items.length > 0) {
      collected.push(...result.items);
      statuses.push({ id: result.source.id, name: result.source.name, status: "rss", error: null });
    } else if (options.noBrowser) {
      statuses.push({
        id: result.source.id,
        name: result.source.name,
        status: "skipped",
        error: result.error ?? (result.source.rssUrl === null ? "no feed (browser disabled)" : "empty feed"),
      });
    } else {
      needBrowser.push(result.source);
    }
  }

  // Phase 2: Playwright fallback for sources without usable RSS.
  if (needBrowser.length > 0) {
    let browser = null;
    try {
      const playwright = await loadPlaywright();
      browser = await launchChromium(playwright);
      const browserResults = await mapPool(needBrowser, Math.min(options.concurrency, 3), async (source) => {
        try {
          const raw = await scrapeListing(browser, source, options);
          const items = raw.map((entry) => buildItem(entry, source, now, "browser")).filter(isUsableItem);
          return { source, items, error: null };
        } catch (error) {
          return { source, items: [], error: String(error?.message ?? error) };
        }
      });
      for (const result of browserResults) {
        collected.push(...result.items);
        statuses.push({
          id: result.source.id,
          name: result.source.name,
          status: result.items.length > 0 ? "browser" : "failed",
          error: result.error,
        });
      }
    } catch (error) {
      for (const source of needBrowser) {
        statuses.push({ id: source.id, name: source.name, status: "failed", error: String(error?.message ?? error) });
      }
    } finally {
      if (browser) await browser.close().catch(() => {});
    }
  }

  // Phase 3: filter, dedupe, trends, rank.
  const inWindow = dedupeItems(
    collected.filter((item) => withinWindow(item, options.days, now, options.allowUndated)),
  );
  inWindow.forEach((item, index) => {
    item._index = index;
  });

  const trends = detectTrends(inWindow, options.minTrendCount, options.topTrends);
  assignTrends(inWindow, trends);

  const articles = inWindow
    .map((item) => ({ ...item, score: scoreItem(item, options.days, now) }))
    .sort((a, b) => compareItems(a, b, options.sort))
    .slice(0, options.topArticles);

  const companies = new Set(inWindow.map((item) => item.company)).size;
  const generatedAt = new Date(now).toISOString().replace("T", " ").slice(0, 16) + " UTC";

  const output = options.json
    ? `${JSON.stringify(
        {
          generatedAt,
          days: options.days,
          companies,
          count: articles.length,
          trends: trends.map((trend) => ({
            phrase: trend.phrase,
            count: trend.count,
            companies: trend.companies,
            examples: [...trend.items]
              .slice(0, 3)
              .map((index) => inWindow[index])
              .filter(Boolean)
              .map((item) => ({ title: item.title, url: item.url, company: item.company })),
          })),
          articles: articles.map(publicItem),
          sources: statuses,
        },
        null,
        2,
      )}\n`
    : renderMarkdown(articles, trends, inWindow, options, generatedAt, companies);

  if (options.out) writeFileSync(options.out, output);
  else process.stdout.write(output);

  const counts = statuses.reduce((acc, status) => {
    acc[status.status] = (acc[status.status] ?? 0) + 1;
    return acc;
  }, {});
  const summary = Object.entries(counts)
    .map(([status, count]) => `${count} ${status}`)
    .join(", ");
  process.stderr.write(
    `Checked ${sources.length} sources (${summary}); kept ${articles.length} articles from ${companies} companies, ${trends.length} trends.\n`,
  );
  const failed = statuses.filter((status) => status.status === "failed");
  for (const source of failed) {
    process.stderr.write(`  failed: ${source.id} — ${source.error ?? "unknown error"}\n`);
  }

  // Distinguish a degraded run from success so automation can react. `skipped`
  // (e.g. --no-browser on a no-feed source) is intentional and does not count.
  if (failed.length > 0 || articles.length === 0) {
    process.exitCode = 3;
    process.stderr.write(
      `Degraded collection: ${failed.length} source(s) failed, ${articles.length} article(s) kept (exit 3).\n`,
    );
  }
}

run().catch((error) => {
  process.stderr.write(`engineering-blog-trends failed: ${error?.message ?? error}\n`);
  process.exitCode = 1;
});
