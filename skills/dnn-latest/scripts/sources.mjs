// Source registry for the dnn-latest skill.
//
// Each entry is one place to look for recent deep-neural-network research.
// `kind` selects the extractor:
//   - "rss"  : fetch the feed through the browser and read item/entry nodes
//   - "html" : load the page, then extract headline anchors (optionally filtered
//              by `linkPattern`) and their surrounding date/description
//
// `authority` (1-5) is a static prior used by the importance score. It reflects
// how central the source usually is to DNN research, not its popularity.
//
// `linkPattern` is a JavaScript regular-expression string matched against the
// resolved absolute URL. Use it when a listing page mixes article links with
// navigation. Entries without it use the generic headline heuristic.

export const SOURCES = [
  // ---------------------------------------------------------------------------
  // Preprints and primary literature
  // ---------------------------------------------------------------------------
  {
    id: "arxiv-cs-lg",
    name: "arXiv cs.LG (Machine Learning)",
    category: "preprints",
    kind: "rss",
    url: "https://rss.arxiv.org/rss/cs.LG",
    authority: 5,
  },
  {
    id: "arxiv-cs-cv",
    name: "arXiv cs.CV (Computer Vision)",
    category: "preprints",
    kind: "rss",
    url: "https://rss.arxiv.org/rss/cs.CV",
    authority: 5,
  },
  {
    id: "arxiv-cs-cl",
    name: "arXiv cs.CL (Computation and Language)",
    category: "preprints",
    kind: "rss",
    url: "https://rss.arxiv.org/rss/cs.CL",
    authority: 5,
  },
  {
    id: "arxiv-cs-ai",
    name: "arXiv cs.AI (Artificial Intelligence)",
    category: "preprints",
    kind: "rss",
    url: "https://rss.arxiv.org/rss/cs.AI",
    authority: 4,
  },

  // ---------------------------------------------------------------------------
  // Paper discovery and state-of-the-art tracking
  // ---------------------------------------------------------------------------
  {
    id: "hf-daily-papers",
    name: "Hugging Face Daily Papers",
    category: "paper-discovery",
    kind: "html",
    url: "https://huggingface.co/papers",
    authority: 5,
    linkPattern: "/papers/\\d{4}\\.\\d{4,5}",
    fallbackDate: "today",
    enrich: true,
  },
  {
    id: "paperswithcode",
    name: "Papers with Code (community revival)",
    category: "paper-discovery",
    kind: "html",
    url: "https://paperswithcode.co",
    authority: 4,
    linkPattern: "/paper/\\d{4}\\.\\d{4,5}",
    enrich: true,
  },

  // ---------------------------------------------------------------------------
  // Lab and company research blogs
  // ---------------------------------------------------------------------------
  {
    id: "openai",
    name: "OpenAI News",
    category: "labs",
    kind: "rss",
    url: "https://openai.com/news/rss.xml",
    authority: 5,
  },
  {
    id: "anthropic",
    name: "Anthropic News",
    category: "labs",
    kind: "html",
    url: "https://www.anthropic.com/news",
    authority: 5,
    linkPattern: "/news/[a-z0-9-]+",
    enrich: true,
  },
  {
    id: "deepmind",
    name: "Google DeepMind Blog",
    category: "labs",
    kind: "rss",
    url: "https://deepmind.google/blog/rss.xml",
    authority: 5,
  },
  {
    id: "google-research",
    name: "Google Research Blog",
    category: "labs",
    kind: "rss",
    url: "https://research.google/blog/rss/",
    authority: 5,
  },
  {
    id: "meta-ai",
    name: "Meta AI Blog",
    category: "labs",
    kind: "html",
    url: "https://ai.meta.com/blog/",
    authority: 5,
    linkPattern: "/blog/[a-z0-9-]+/?$",
    enrich: true,
  },
  {
    id: "microsoft-research",
    name: "Microsoft Research Blog",
    category: "labs",
    kind: "rss",
    url: "https://www.microsoft.com/en-us/research/feed/",
    authority: 5,
  },
  {
    id: "nvidia-blog",
    name: "NVIDIA Blog (AI)",
    category: "labs",
    kind: "rss",
    url: "https://blogs.nvidia.com/feed/",
    authority: 4,
  },
  {
    id: "apple-ml",
    name: "Apple Machine Learning Research",
    category: "labs",
    kind: "rss",
    url: "https://machinelearning.apple.com/rss.xml",
    authority: 4,
  },
  {
    id: "amazon-science",
    name: "Amazon Science",
    category: "labs",
    kind: "rss",
    url: "https://www.amazon.science/index.rss",
    authority: 4,
  },
  {
    id: "allenai",
    name: "Allen Institute for AI (AI2)",
    category: "labs",
    kind: "rss",
    url: "https://allenai.org/rss.xml",
    authority: 4,
  },
  {
    id: "eleutherai",
    name: "EleutherAI Blog",
    category: "labs",
    kind: "html",
    url: "https://blog.eleuther.ai/",
    authority: 4,
  },
  {
    id: "bair",
    name: "Berkeley AI Research (BAIR) Blog",
    category: "labs",
    kind: "rss",
    url: "https://bair.berkeley.edu/blog/feed.xml",
    authority: 4,
  },
  {
    id: "mit-news-ai",
    name: "MIT News - Artificial Intelligence",
    category: "labs",
    kind: "rss",
    url: "https://news.mit.edu/rss/topic/artificial-intelligence2",
    authority: 4,
  },
  {
    id: "stanford-hai",
    name: "Stanford HAI News",
    category: "labs",
    kind: "sitemap",
    url: "https://hai.stanford.edu/sitemap.xml",
    authority: 4,
    linkPattern: "/news/[a-z0-9-]+$",
    // The published sitemap uses 127.0.0.1 for news URLs; rewrite to the real host.
    rewriteHost: "hai.stanford.edu",
    titleFromSlug: true,
    enrich: true,
    enrichLimit: 30,
  },
  {
    id: "huggingface-blog",
    name: "Hugging Face Blog",
    category: "labs",
    kind: "rss",
    url: "https://huggingface.co/blog/feed.xml",
    authority: 4,
  },

  // ---------------------------------------------------------------------------
  // Technical newsletters and researcher blogs
  // ---------------------------------------------------------------------------
  {
    id: "import-ai",
    name: "Import AI (Jack Clark)",
    category: "newsletters",
    kind: "rss",
    url: "https://importai.substack.com/feed",
    authority: 5,
  },
  {
    id: "interconnects",
    name: "Interconnects (Nathan Lambert)",
    category: "newsletters",
    kind: "rss",
    url: "https://www.interconnects.ai/feed",
    authority: 4,
  },
  {
    id: "ahead-of-ai",
    name: "Ahead of AI (Sebastian Raschka)",
    category: "newsletters",
    kind: "rss",
    url: "https://magazine.sebastianraschka.com/feed",
    authority: 4,
  },
  {
    id: "the-batch",
    name: "The Batch (DeepLearning.AI)",
    category: "newsletters",
    kind: "sitemap",
    url: "https://www.deeplearning.ai/sitemap.xml",
    authority: 4,
    linkPattern: "/the-batch/(?!about$)[a-z0-9-]+$",
    titleFromSlug: true,
    enrich: true,
  },
  {
    id: "latent-space",
    name: "Latent Space",
    category: "newsletters",
    kind: "rss",
    url: "https://www.latent.space/feed",
    authority: 3,
  },
  {
    id: "last-week-in-ai",
    name: "Last Week in AI",
    category: "newsletters",
    kind: "rss",
    url: "https://lastweekin.ai/feed",
    authority: 3,
  },
  {
    id: "ai-snake-oil",
    name: "AI Snake Oil",
    category: "newsletters",
    kind: "rss",
    url: "https://www.aisnakeoil.com/feed",
    authority: 3,
  },
  {
    id: "the-sequence",
    name: "The Sequence",
    category: "newsletters",
    kind: "rss",
    url: "https://thesequence.substack.com/feed",
    authority: 3,
  },
  {
    id: "lilian-weng",
    name: "Lilian Weng",
    category: "newsletters",
    kind: "rss",
    url: "https://lilianweng.github.io/index.xml",
    authority: 5,
  },
  {
    id: "sebastian-ruder",
    name: "Sebastian Ruder",
    category: "newsletters",
    kind: "rss",
    url: "https://www.ruder.io/rss/",
    authority: 3,
  },
  {
    id: "jay-alammar",
    name: "Jay Alammar",
    category: "newsletters",
    kind: "rss",
    url: "https://jalammar.github.io/feed.xml",
    authority: 3,
  },
  {
    id: "karpathy",
    name: "Andrej Karpathy",
    category: "newsletters",
    kind: "rss",
    url: "https://karpathy.github.io/feed.xml",
    authority: 4,
  },

  // ---------------------------------------------------------------------------
  // Community signal
  // ---------------------------------------------------------------------------
  {
    id: "hacker-news-ml",
    name: "Hacker News - machine learning",
    category: "community",
    kind: "rss",
    url: "https://hnrss.org/newest?q=machine+learning",
    authority: 2,
  },
];

export const CATEGORY_WEIGHT = {
  preprints: 6,
  "paper-discovery": 5,
  labs: 4,
  newsletters: 2,
  community: 1,
};

export function findSources(ids) {
  if (ids.length === 0) return SOURCES;
  const wanted = new Set(ids.map((id) => id.trim()).filter(Boolean));
  const selected = SOURCES.filter((source) => wanted.has(source.id));
  const known = new Set(selected.map((source) => source.id));
  const unknown = [...wanted].filter((id) => !known.has(id));
  if (unknown.length > 0) {
    throw new Error(
      `unknown source id(s): ${unknown.join(", ")}. Known ids: ${SOURCES.map((s) => s.id).join(", ")}`,
    );
  }
  return selected;
}
