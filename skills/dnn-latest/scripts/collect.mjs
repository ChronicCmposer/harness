#!/usr/bin/env bun
// Collect recent deep-neural-network articles from the sources in sources.mjs,
// using Playwright to render both RSS feeds and HTML listing pages.
//
// Usage:
//   bun scripts/collect.mjs [options]
//
// Options:
//   --days <n>            Recency window in days (default 14)
//   --sources <ids>       Comma-separated source ids (default: all)
//   --max-per-source <n>  Cap items kept per source after ranking (default 20)
//   --enrich-limit <n>    Max article pages fetched per source for dates (default 12)
//   --concurrency <n>     Pages fetched in parallel (default 4)
//   --timeout <seconds>   Per-source navigation timeout (default 30)
//   --settle <ms>         Extra wait after DOM ready for JS pages (default 1200)
//   --sort <score|date>   Ranking order (default score)
//   --allow-undated       Keep items whose date could not be parsed
//   --json                Emit structured JSON instead of markdown
//   --out <path>          Write output to a file instead of stdout
//   --help                Show this help

import { writeFileSync } from "node:fs";
import { parseArgs } from "node:util";
import { CATEGORY_WEIGHT, findSources } from "./sources.mjs";

const PLAYWRIGHT_CANDIDATES = ["playwright"];
const PLAYWRIGHT_WS_ENDPOINT = process.env.PLAYWRIGHT_WS_ENDPOINT?.trim() || null;

const SIGNAL_TERMS = [
  "state of the art",
  "sota",
  "breakthrough",
  "we introduce",
  "new model",
  "open-source",
  "open source",
  "scaling law",
  "benchmark",
  "architecture",
  "interpretability",
  "reasoning",
  "multimodal",
  "agent",
  "training",
  "dataset",
  "transformer",
  "diffusion",
  "reinforcement learning",
  "alignment",
  "efficient",
];

const RELATIVE_UNIT_MS = {
  minute: 60_000,
  hour: 3_600_000,
  day: 86_400_000,
  week: 604_800_000,
  month: 2_592_000_000,
};

const DAY_MS = 86_400_000;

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
      "max-per-source": { type: "string" },
      "enrich-limit": { type: "string" },
      concurrency: { type: "string" },
      timeout: { type: "string" },
      settle: { type: "string" },
      sort: { type: "string" },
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
  if (sort !== "score" && sort !== "date") fail(`--sort must be "score" or "date", got ${JSON.stringify(sort)}`);

  return {
    days: positiveInt(values.days, 14, "--days"),
    sourceIds: (values.sources ?? "").split(",").map((id) => id.trim()).filter(Boolean),
    maxPerSource: positiveInt(values["max-per-source"], 20, "--max-per-source"),
    enrichLimit: positiveInt(values["enrich-limit"], 12, "--enrich-limit"),
    concurrency: positiveInt(values.concurrency, 4, "--concurrency"),
    timeoutMs: positiveInt(values.timeout, 30, "--timeout") * 1000,
    settleMs: values.settle === undefined ? 1200 : Math.max(0, Number(values.settle) || 0),
    sort,
    allowUndated: Boolean(values["allow-undated"]),
    json: Boolean(values.json),
    out: values.out ?? null,
  };
}

const HELP_TEXT = `
Collect recent DNN research articles with Playwright.

  bun scripts/collect.mjs [options]

  --days <n>            Recency window in days (default 14)
  --sources <ids>       Comma-separated source ids (default: all)
  --max-per-source <n>  Cap items kept per source after ranking (default 20)
  --enrich-limit <n>    Max article pages fetched per source for dates (default 12)
  --concurrency <n>     Pages fetched in parallel (default 4)
  --timeout <seconds>   Per-source navigation timeout (default 30)
  --settle <ms>         Extra wait after DOM ready for JS pages (default 1200)
  --sort <score|date>   Ranking order (default score)
  --allow-undated       Keep items whose date could not be parsed
  --json                Emit structured JSON instead of markdown
  --out <path>          Write output to a file instead of stdout
  --help                Show this help
`;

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
    `playwright is not available (${lastError?.message ?? "unknown error"}). ` +
      "Install the shared skills/node_modules package.",
  );
}

async function launchChromium(playwright) {
  if (PLAYWRIGHT_WS_ENDPOINT) return playwright.chromium.connect(PLAYWRIGHT_WS_ENDPOINT);
  return playwright.chromium.launch({ headless: true });
}

// ---------------------------------------------------------------------------
// Parsing helpers. Every value crossing into the item model is parsed here once.
// ---------------------------------------------------------------------------

function toIsoDate(date) {
  if (!(date instanceof Date) || Number.isNaN(date.getTime())) return null;
  return date.toISOString().slice(0, 10);
}

function parseRelativeDate(text, now) {
  const match = text.match(/(\d+)\s*(minute|hour|day|week|month)s?\s+ago/i);
  if (!match) return null;
  const amount = Number(match[1]);
  const unit = match[2].toLowerCase();
  return toIsoDate(new Date(now - amount * RELATIVE_UNIT_MS[unit]));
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

function decodeNumericEntities(text) {
  return text.replace(/&#(x?)([0-9a-f]+);/gi, (match, hexMarker, digits) => {
    const code = Number.parseInt(digits, hexMarker === "" ? 10 : 16);
    if (!Number.isFinite(code) || code < 0 || code > 0x10ffff) return match;
    try {
      return String.fromCodePoint(code);
    } catch {
      return match;
    }
  });
}

function cleanText(value, maxLength) {
  if (typeof value !== "string") return "";
  const text = decodeNumericEntities(value)
    .replace(/<[^>]*>/g, " ")
    .replace(/&nbsp;/gi, " ")
    .replace(/&amp;/gi, "&")
    .replace(/&lt;/gi, "<")
    .replace(/&gt;/gi, ">")
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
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
    if (/^(utm_|fbclid$|gclid$)/i.test(key)) url.searchParams.delete(key);
  }
  return url.toString();
}

// ---------------------------------------------------------------------------
// Page extractors. They return raw candidate objects; mapping happens in Node.
// ---------------------------------------------------------------------------

async function extractRss(page) {
  return page.evaluate(() => {
    // Some feeds are served as text/plain and rendered as a text document, so
    // they never become an XML DOM. Re-parse the raw text when that happens.
    let root = document;
    if (document.querySelectorAll("item, entry").length === 0) {
      const raw = document.body?.innerText ?? document.documentElement?.textContent ?? "";
      const parsed = new DOMParser().parseFromString(raw, "application/xml");
      if (parsed.getElementsByTagName("parsererror").length === 0) root = parsed;
    }

    const text = (node, tag) => node.getElementsByTagName(tag)[0]?.textContent?.trim() ?? "";
    return [...root.querySelectorAll("item, entry")].map((node) => {
      const linkNode = node.getElementsByTagName("link")[0];
      const link = linkNode?.getAttribute("href") ?? linkNode?.textContent?.trim() ?? "";
      return {
        title: text(node, "title"),
        url: link,
        dateRaw:
          text(node, "pubDate") ||
          text(node, "published") ||
          text(node, "updated") ||
          text(node, "dc:date"),
        description:
          text(node, "content:encoded") ||
          text(node, "description") ||
          text(node, "summary") ||
          text(node, "content"),
      };
    });
  });
}

async function extractHtml(page, source) {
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
        const nodes = Array.isArray(data) ? data : [data];
        for (const node of nodes.flatMap(flattenGraph)) {
          const url = node.url ?? node.mainEntityOfPage?.["@id"] ?? node["@id"];
          const date = node.datePublished ?? node.dateCreated ?? node.dateModified;
          if (typeof url === "string" && typeof date === "string") jsonLdDates.set(url, date);
        }
      }

      const seen = new Set();
      const candidates = [];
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
        if (seen.has(url.href)) continue;

        const container = anchor.closest("article, li, section, div") ?? anchor.parentElement;
        // Cards often wrap only an image in the anchor; fall back to the card heading.
        const heading = container?.querySelector("h1, h2, h3, h4")?.textContent ?? "";
        const title = (anchor.textContent || heading || anchor.getAttribute("title") || "")
          .replace(/\s+/g, " ")
          .trim();
        if (title.length < 15 || title.length > 220) continue;
        seen.add(url.href);

        const timeNode = container?.querySelector("time");
        const containerText = (container?.textContent ?? "").replace(/\s+/g, " ").trim();
        const dateRaw =
          timeNode?.getAttribute("datetime") ||
          timeNode?.textContent ||
          extractDateLike(containerText) ||
          jsonLdDates.get(url.href) ||
          jsonLdDates.get(anchor.getAttribute("href")) ||
          "";

        candidates.push({
          title,
          url: url.href,
          dateRaw,
          description: container?.querySelector("p")?.textContent ?? "",
        });
        if (candidates.length >= limit) break;
      }
      return candidates;

      function flattenGraph(node) {
        if (!node || typeof node !== "object") return [];
        const graph = Array.isArray(node["@graph"]) ? node["@graph"] : [];
        return [node, ...graph];
      }

      function isNavigationLike(url) {
        const path = url.pathname.toLowerCase();
        return /\/(tag|tags|category|categories|author|authors|page|search|about|contact|privacy|terms|login|signup|subscribe|feed|rss)(\/|$)/.test(
          path,
        );
      }

      function extractDateLike(text) {
        const patterns = [
          /\b\d{4}-\d{2}-\d{2}\b/,
          /\b[A-Z][a-z]{2,8}\s+\d{1,2},\s+\d{4}\b/,
          /\b\d{1,2}\s+[A-Z][a-z]{2,8}\s+\d{4}\b/,
          /\b[A-Z][a-z]{2,8}\s+\d{1,2}\b/,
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
    { linkPattern: source.linkPattern ?? null, limit: 80 },
  );
}

async function extractSitemap(page, source) {
  return page.evaluate(
    ({ linkPattern, rewriteHost }) => {
      // XML is usually parsed as a DOM already; fall back to re-parsing text for
      // servers that emit it as text/plain.
      let doc = document;
      if (document.querySelectorAll("url").length === 0) {
        const raw = document.body?.innerText ?? new XMLSerializer().serializeToString(document);
        doc = new DOMParser().parseFromString(raw, "application/xml");
      }
      const pattern = linkPattern ? new RegExp(linkPattern) : null;
      return [...doc.querySelectorAll("url")]
        .map((node) => ({
          loc: node.getElementsByTagName("loc")[0]?.textContent?.trim() ?? "",
          lastmod: node.getElementsByTagName("lastmod")[0]?.textContent?.trim() ?? "",
        }))
        .map((entry) => ({
          ...entry,
          loc:
            rewriteHost === null
              ? entry.loc
              : entry.loc.replace(/^https?:\/\/[^/]+/, `https://${rewriteHost}`),
        }))
        .filter((entry) => entry.loc !== "" && (pattern === null || pattern.test(entry.loc)))
        .map((entry) => {
          const slug = new URL(entry.loc).pathname.split("/").filter(Boolean).pop() ?? "";
          return {
            title: slug
              .replace(/[-_]+/g, " ")
              .replace(/\b\w/g, (character) => character.toUpperCase())
              .replace(/\b(Ai|Llm|Gpu|Ml|Nlp|Cv|Rl|Api|Dnn)\b/g, (term) => term.toUpperCase()),
            url: entry.loc,
            dateRaw: entry.lastmod,
            description: "",
          };
        });
    },
    { linkPattern: source.linkPattern ?? null, rewriteHost: source.rewriteHost ?? null },
  );
}

// Some listing pages (or sitemaps) do not carry a per-item date or summary.
// For sources flagged `enrich`, visit the article page and read its metadata.
async function readArticleMetadata(context, url, options) {
  const page = await context.newPage();
  try {
    page.setDefaultNavigationTimeout(options.timeoutMs);
    await page.goto(url, { waitUntil: "domcontentloaded", timeout: options.timeoutMs });
    await page.waitForTimeout(250);
    return await page.evaluate(() => {
      const meta = (selector) => document.querySelector(selector)?.getAttribute("content") ?? "";
      const title =
        meta('meta[property="og:title"]') ||
        document.querySelector("h1")?.textContent ||
        document.title;
      let description = meta('meta[name="description"]') || meta('meta[property="og:description"]');
      let dateRaw =
        meta('meta[property="article:published_time"]') ||
        meta('meta[name="article:published_time"]') ||
        meta('meta[name="date"]') ||
        meta('meta[property="og:updated_time"]');

      if (dateRaw === "" || description.length < 80) {
        for (const script of document.querySelectorAll('script[type="application/ld+json"]')) {
          let data;
          try {
            data = JSON.parse(script.textContent);
          } catch {
            continue;
          }
          const nodes = (Array.isArray(data) ? data : [data]).flatMap(flattenGraph);
          for (const node of nodes) {
            if (dateRaw === "" && (node.datePublished || node.dateCreated)) {
              dateRaw = node.datePublished || node.dateCreated;
            }
            if (description.length < 80 && typeof node.description === "string") {
              description = node.description;
            }
          }
          if (dateRaw !== "" && description.length >= 80) break;
        }
      }
      if (dateRaw === "") {
        const time = document.querySelector("time[datetime]");
        dateRaw = time?.getAttribute("datetime") || time?.textContent || "";
      }
      if (dateRaw === "") {
        const match = (document.body?.innerText ?? "").match(/\b[A-Z][a-z]{2,8}\s+\d{1,2},\s+\d{4}\b/);
        dateRaw = match?.[0] ?? "";
      }
      if (description.length < 80) {
        const paragraph = [...document.querySelectorAll("p")]
          .map((node) => node.textContent.trim())
          .find((text) => text.length >= 80);
        if (paragraph) description = paragraph;
      }
      return { title, description, dateRaw };

      function flattenGraph(node) {
        if (!node || typeof node !== "object") return [];
        const graph = Array.isArray(node["@graph"]) ? node["@graph"] : [];
        return [node, ...graph];
      }
    });
  } catch {
    return null;
  } finally {
    await page.close().catch(() => {});
  }
}

async function enrichItems(context, items, source, options, now) {
  const needsEnrichment = (item) =>
    item.date === null || item.description === "" || source.titleFromSlug === true;
  const limit = source.enrichLimit ?? options.enrichLimit;
  const targets = items
    .filter(needsEnrichment)
    .sort((a, b) => b.score - a.score)
    .slice(0, limit);

  const metadata = await Promise.all(
    targets.map((item) => readArticleMetadata(context, item.url, options)),
  );
  const byUrl = new Map(targets.map((item, index) => [item.url, metadata[index]]));

  return items.map((item) => {
    const meta = byUrl.get(item.url);
    if (!meta) return item;
    const date = item.date ?? parseDate(meta.dateRaw, now);
    const description = item.description === "" ? cleanText(meta.description, 240) : item.description;
    const isBotPage = /^(security verification|just a moment|access denied|attention required|are you a robot|page not found)/i.test(
      meta.title ?? "",
    );
    const title =
      source.titleFromSlug && !isBotPage && (meta.title ?? "").length >= 8
        ? cleanText(meta.title, 200)
        : item.title;
    return scoreItem({ ...item, title, date, description }, options.days, now);
  });
}

// ---------------------------------------------------------------------------
// Item model: parse raw candidates into trusted items, then rank.
// ---------------------------------------------------------------------------

function isUsableItem(item) {
  return item.title !== "" && item.url !== null;
}

function stripArxivPreamble(text) {
  return text.replace(/^arXiv:\S+\s+Announce Type:\s*\S+\s+Abstract:\s*/i, "");
}

function cleanDescription(raw, source) {
  let description = typeof raw === "string" ? raw : "";
  if (source.id.startsWith("arxiv-")) description = stripArxivPreamble(description);
  if (source.id === "hacker-news-ml") description = description.replace(/Article URL:.*$/i, "");
  return cleanText(description, 240);
}

function buildItem(raw, source, now) {
  const parsedDate = parseDate(raw.dateRaw, now);
  const date = parsedDate ?? (source.fallbackDate === "today" ? toIsoDate(new Date(now)) : null);
  return {
    title: cleanText(raw.title, 200),
    url: canonicalUrl(raw.url, source.url),
    date,
    description: cleanDescription(raw.description, source),
    source: { id: source.id, name: source.name, category: source.category, authority: source.authority },
  };
}

function scoreItem(item, days, now) {
  const ageDays = item.date === null ? days : Math.max(0, (now - Date.parse(item.date)) / DAY_MS);
  const recency = Math.max(0, days - ageDays) * 2;
  const haystack = `${item.title} ${item.description}`.toLowerCase();
  const hits = SIGNAL_TERMS.filter((term) => haystack.includes(term)).length;
  const signal = Math.min(12, hits * 3);
  const authority = item.source.authority * 10;
  const category = CATEGORY_WEIGHT[item.source.category] ?? 0;
  return { ...item, score: authority + category + recency + signal };
}

function withinWindow(item, days, now, allowUndated) {
  if (item.date === null) return allowUndated;
  const ageDays = (now - Date.parse(item.date)) / DAY_MS;
  return ageDays >= -2 && ageDays <= days;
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

function dedupeKey(item) {
  const match = `${item.url} ${item.title}`.match(/(\d{4}\.\d{4,5})/);
  return match === null ? item.url : `arxiv:${match[1]}`;
}

function dedupeAndCap(items, maxPerSource) {
  const bestByUrl = new Map();
  for (const item of items) {
    const key = dedupeKey(item);
    const existing = bestByUrl.get(key);
    if (existing === undefined || item.score > existing.score) bestByUrl.set(key, item);
  }

  const perSource = new Map();
  const kept = [];
  for (const item of bestByUrl.values()) {
    const count = perSource.get(item.source.id) ?? 0;
    if (count >= maxPerSource) continue;
    perSource.set(item.source.id, count + 1);
    kept.push(item);
  }
  return kept;
}

// ---------------------------------------------------------------------------
// Collection
// ---------------------------------------------------------------------------

async function extractRawItems(page, source) {
  if (source.kind === "rss") return extractRss(page);
  if (source.kind === "html") return extractHtml(page, source);
  if (source.kind === "sitemap") return extractSitemap(page, source);
  fail(`source ${source.id} has unknown kind ${JSON.stringify(source.kind)}`);
}

async function collectSource(context, source, options, now) {
  const page = await context.newPage();
  try {
    page.setDefaultNavigationTimeout(options.timeoutMs);
    await page.goto(source.url, { waitUntil: "domcontentloaded", timeout: options.timeoutMs });
    await page.waitForLoadState("networkidle", { timeout: Math.min(5000, options.timeoutMs) }).catch(() => {});
    if (options.settleMs > 0) await page.waitForTimeout(options.settleMs);

    const rawItems = await extractRawItems(page, source);
    let items = rawItems
      .map((raw) => buildItem(raw, source, now))
      .filter(isUsableItem)
      .map((item) => scoreItem(item, options.days, now));
    // Sitemap dates are authoritative, so drop stale entries before paying for
    // per-article enrichment.
    if (source.kind === "sitemap") {
      items = items.filter((item) => item.date === null || withinWindow(item, options.days, now, false));
    }
    if (source.enrich === true) items = await enrichItems(context, items, source, options, now);
    return { source, items, error: null };
  } catch (error) {
    return { source, items: [], error: String(error?.message ?? error) };
  } finally {
    await page.close().catch(() => {});
  }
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

function renderMarkdown(items, options, generatedAt) {
  const lines = [
    `# DNN research — last ${options.days} days`,
    "",
    `_Generated ${generatedAt} · ${items.length} items from ${options.checkedSources} sources_`,
    "",
  ];
  for (const item of items) {
    const description = item.description === "" ? "No description." : item.description;
    lines.push(`- **${item.title}** — ${item.url} — ${item.date ?? "undated"} — ${description}`);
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
  options.checkedSources = sources.length;

  const now = Date.now();
  const playwright = await loadPlaywright();
  const browser = await launchChromium(playwright);

  try {
    const context = await browser.newContext({ bypassCSP: true });
    const results = await mapPool(sources, options.concurrency, (source) =>
      collectSource(context, source, options, now),
    );

    const failed = results.filter((result) => result.error !== null);
    const collected = results.flatMap((result) => result.items);

    const ranked = collected
      .filter((item) => withinWindow(item, options.days, now, options.allowUndated))
      .sort((a, b) => compareItems(a, b, options.sort));
    const items = dedupeAndCap(ranked, options.maxPerSource);
    items.sort((a, b) => compareItems(a, b, options.sort));

    const generatedAt = new Date(now).toISOString().replace("T", " ").slice(0, 16) + " UTC";
    const output = options.json
      ? `${JSON.stringify({ generatedAt, days: options.days, count: items.length, items }, null, 2)}\n`
      : renderMarkdown(items, options, generatedAt);

    if (options.out) writeFileSync(options.out, output);
    else process.stdout.write(output);

    const failedNote =
      failed.length === 0
        ? "all sources OK"
        : `${failed.length} source(s) failed: ${failed.map((r) => r.source.id).join(", ")}`;
    process.stderr.write(
      `Checked ${sources.length} sources, kept ${items.length} items in the last ${options.days} days (${failedNote}).\n`,
    );
  } finally {
    await browser.close().catch(() => {});
  }
}

run().catch((error) => {
  process.stderr.write(`dnn-latest failed: ${error?.message ?? error}\n`);
  process.exitCode = 1;
});
