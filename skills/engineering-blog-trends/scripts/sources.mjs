// Source registry for the engineering-blog-trends skill.
//
// Each entry is one company's engineering / technical blog. The collector is
// RSS-first: `rssUrl` is fetched directly when set. When a source has no feed,
// the fetch fails, or the feed yields nothing, the collector falls back to
// loading `blogUrl` in headless Chromium and scraping the article listing.
//
// Fields:
//   id          stable kebab-case identifier (used by --sources)
//   name        display name
//   company     company / lab the blog belongs to
//   blogUrl     human-facing listing page (browser fallback + citation target)
//   rssUrl      RSS/Atom feed, or null when the site publishes none
//   linkPattern optional JS-regex string limiting which anchors count as
//               articles during the browser fallback (matched on absolute URL)
//   authority   1-5 static prior for ranking (not a popularity claim)

export const SOURCES = [
  // --- Required companies ---------------------------------------------------
  {
    id: "openai",
    name: "OpenAI Engineering",
    company: "OpenAI",
    blogUrl: "https://openai.com/news/engineering/",
    rssUrl: "https://openai.com/news/engineering/rss.xml",
    authority: 5,
  },
  {
    id: "anthropic",
    name: "Anthropic Engineering",
    company: "Anthropic",
    blogUrl: "https://www.anthropic.com/engineering",
    rssUrl: null,
    linkPattern: "anthropic\\.com/(engineering|research|news)/[^/?#]+",
    authority: 5,
  },
  {
    id: "meta",
    name: "Engineering at Meta",
    company: "Meta",
    blogUrl: "https://engineering.fb.com/",
    rssUrl: "https://engineering.fb.com/feed/",
    authority: 4,
  },
  {
    id: "google",
    name: "Google Research Blog",
    company: "Google",
    blogUrl: "https://research.google/blog/",
    rssUrl: "https://research.google/blog/rss/",
    authority: 5,
  },
  {
    id: "nvidia",
    name: "NVIDIA Technical Blog",
    company: "NVIDIA",
    blogUrl: "https://developer.nvidia.com/blog/",
    rssUrl: "https://developer.nvidia.com/blog/feed",
    authority: 4,
  },
  {
    id: "alibaba",
    name: "Alibaba Cloud Blog",
    company: "Alibaba",
    blogUrl: "https://www.alibabacloud.com/blog",
    rssUrl: null,
    linkPattern: "alibabacloud\\.com/blog/[^/?#]+_\\d+",
    authority: 3,
  },
  {
    id: "deepseek",
    name: "DeepSeek News",
    company: "DeepSeek",
    blogUrl: "https://www.deepseek.com/en/news/",
    rssUrl: null,
    linkPattern: "deepseek\\.com/(en/)?news/[a-z0-9-]+/?$",
    authority: 4,
  },

  // --- Additional related companies ----------------------------------------
  {
    id: "microsoft-research",
    name: "Microsoft Research Blog",
    company: "Microsoft",
    blogUrl: "https://www.microsoft.com/en-us/research/blog/",
    rssUrl: "https://www.microsoft.com/en-us/research/feed/",
    authority: 4,
  },
  {
    id: "amazon-science",
    name: "Amazon Science Blog",
    company: "Amazon",
    blogUrl: "https://www.amazon.science/blog",
    rssUrl: "https://www.amazon.science/index.rss",
    authority: 4,
  },
  {
    id: "apple-ml",
    name: "Apple Machine Learning Research",
    company: "Apple",
    blogUrl: "https://machinelearning.apple.com/",
    rssUrl: "https://machinelearning.apple.com/rss.xml",
    authority: 4,
  },
  {
    id: "huggingface",
    name: "Hugging Face Blog",
    company: "Hugging Face",
    blogUrl: "https://huggingface.co/blog",
    rssUrl: "https://huggingface.co/blog/feed.xml",
    authority: 3,
  },
  {
    id: "databricks",
    name: "Databricks Blog",
    company: "Databricks",
    blogUrl: "https://www.databricks.com/blog",
    rssUrl: "https://www.databricks.com/feed",
    authority: 3,
  },
  {
    id: "together-ai",
    name: "Together AI Blog",
    company: "Together AI",
    blogUrl: "https://www.together.ai/blog",
    rssUrl: "https://www.together.ai/blog/rss.xml",
    authority: 3,
  },
  {
    id: "spotify",
    name: "Spotify Engineering",
    company: "Spotify",
    blogUrl: "https://engineering.atspotify.com/",
    rssUrl: "https://engineering.atspotify.com/feed",
    authority: 3,
  },
  {
    id: "netflix",
    name: "Netflix Tech Blog",
    company: "Netflix",
    blogUrl: "https://netflixtechblog.com/",
    rssUrl: "https://netflixtechblog.com/feed",
    authority: 3,
  },
];

export function findSources(ids) {
  if (ids.length === 0) return SOURCES;
  const byId = new Map(SOURCES.map((source) => [source.id, source]));
  return ids.map((id) => {
    const source = byId.get(id);
    if (source === undefined) {
      throw new Error(
        `unknown source id ${JSON.stringify(id)}; known ids: ${SOURCES.map((s) => s.id).join(", ")}`,
      );
    }
    return source;
  });
}
