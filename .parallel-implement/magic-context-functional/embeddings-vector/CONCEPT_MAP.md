# Magic Context — Embeddings & Vector Use, as Seen by the Model

A **functional/behavioral** map of `@cortexkit/opencode-magic-context@0.49.125`,
narrowly scoped to the embedding and vector-retrieval components *as a tool the
model invokes*. It is not a packaging or install map. Read top to bottom:
panel (a) separates the background write path from the model-invoked read path;
panel (b) numbers one `ctx_search` call; panel (c) zooms the vector lane, fusion,
rerank, and the cold-pool boundary; panel (d) resolves each symbol to the shipped
file that defines it.

Evidence provenance: the package ships no TypeScript for this runtime, so all
behaviour below was read from the shipped `dist/**/*.d.ts`, the bundled
`dist/*.js`, and `README.md`. Any symbol not found there is marked rather than
asserted. Line-anchored citations live in `REPORT.md`.

```text
  (a) BIG PICTURE — TOOL-FACING RETRIEVAL vs BACKGROUND INGESTION

  MODEL (OpenCode agent)                                            OPERATOR (human)
  ┌──────────────────────────────────────────────────────────┐      ┌──────────────────────────────────────────────────────────────────┐
  │tool call: ctx_search                                     │      │command: /ctx-embed  (status | start | pause)                     │
  │args: query, sources[], limit,                            │      │manual backfill of session compartment chunks                     │
  │      from/to (inclusive UTC date range)                  │      └──────────────────────────────────────────────────────────────────┘
  └──────────────────────────────────────────────────────────┘
                                │   READ / TOOL  (synchronous, one call)                              │
                                ▼                                                                     ▼
  ┌──────────────────────────────────────────────────────────┐      ┌──────────────────────────────────────────────────────────────────┐
  │unifiedSearch()  (search.ts)                              │      │embedSessionCompartmentChunks()                                   │
  │  embedQuery -> Float32 query vector                      │      │  same provider + same context.db                                 │
  │  lanes in parallel -> RRF fusion                         │      └──────────────────────────────────────────────────────────────────┘
  │  optional rerank (prose query only)                      │
  └──────────────────────────────────────────────────────────┘
                                │ reads vectors keyed by model_id                                     │ writes BLOB vectors
                                │                                                                     │
                                └─────────────────────────────────────┬───────────────────────────────┘
                                                                      ▼
  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │SQLite context.db  —  plain tables with BLOB columns  (NO sqlite-vec / vec0 extension)                                                │
  │  memory_embeddings(memory_id, embedding BLOB, model_id)                                                                              │
  │  compartment_chunk_embeddings(compartment_id, vector BLOB, model_id, dims, chunk_hash)                                               │
  │  git_commit_embeddings(sha, embedding BLOB, model_id)   |   primers.question_embedding/model                                         │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                                                      ▲  async writes
                                                                      │
  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │WRITE / INGEST  (background; asynchronous; never blocks the model's tool call)                                                        │
  │  historian publishes compartment -> chunk-embedding writer/worker -> embedBatch -> replace rows                                      │
  │  memory write -> saveEmbeddingIfHashMatches; sweep/backfill unembedded memories                                                      │
  │  git indexer (opt-in) -> commit vectors; primer candidates -> question_embedding                                                     │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                                                      │ embed(texts) provider call
                                                                      ▼
  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │EMBEDDING PROVIDERS  (config embedding.provider)                                                                                      │
  │  local             ONNX Xenova/all-MiniLM-L6-v2 (native or WASM; inside a worker)                                                    │
  │  openai-compatible HTTP POST <endpoint>/embeddings (this is also how Ollama is reached)                                              │
  │  synapse           certified daemon lane (SYNAPSE_DEFAULT_MODEL=gte-modernbert-base-f16) + fallback                                  │
  │  off               no vectors at all; all retrieval falls back to FTS                                                                │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘

  (b) MODEL TOOL CALL — ctx_search, end to end (one synchronous call)

  [1] tool schema  (ctx-search/tools.ts)
      query, sources?, limit?, from?, to?   (from/to = YYYY-MM-DD or full ISO datetime)
      limit default 10  ->  clamp min(25, max(1, floor(limit)))   MAX_UNIFIED_SEARCH_LIMIT = 25
      │
      ▼
  [2] ctx_search.execute -> parse dates, resolve visibleMemoryIds + projectPath
      memoryEnabled / embeddingEnabled from project embedding snapshot; explicitSearch = true
      │
      ▼
  [3] unifiedSearch(db, sessionId, projectPath, query, opts)
      resolve active sources; message FTS runs first, then the embedding + other lanes
      │
      ▼
      ┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
      │PARALLEL LANES  (memory / chunk / primer / git / note run together, Promise.all)                                      │
      │  [4a] message FTS    searchMessageHistory(): bm25, maxOrdinal cutoff, date, probe literals                           │
      │  [4b] query embed    embedTextForProject('query'): 5s deadline -> {vector, modelId, ...}                             │
      │  [4c] memory         FTS + vector (cosine; rows from another model_id are skipped)                                   │
      │  [4d] chunk vector   warm decoded pool -> cosine per row (cold pool => lane skipped)                                 │
      │  [4e] primers/git/notes   FTS + vector;  git semantic only when opt-in index exists                                  │
      └──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
      │
      ▼
  [5] merge message + compartment results (RRF_k); per-lane hits captured for rerank
      │
      ▼
  [6] compareUnifiedResults: score * sourceBoost -> sort -> slice(limit)
      sourceBoost: memory 1.3 | message 1.275 | primer 1.25 | git 1.2
      │
      ▼
  [7] rerank? only if explicitSearch && isProseQuery && provider != off
      fuseSearchLanes (equal-weight RRF, k=60, top 20) -> prepareReranker -> rerankSearchResults
      any failure / timeout / absent -> keep the fused baseline unchanged
      │
      ▼
  [8] formatSearchResults -> plain-text ranked hits to the model (+ ctx_expand hint)

  (c) ZOOM — vector lane, fusion, rerank, and the cold-pool boundary

  query text
      │ embedTextForProject('query')  [5s deadline; the tool's abort signal cancels the call]
      ▼
  q = Float32Array  +  {modelId, chunkModelId, generation}
      │
      ▼
  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │READ SIDE (stored vectors only; no vector index — full scan + dot product per lane)                                                   │
  │  memory    getProjectEmbeddings(db, project, modelId) -> Map<id,{embedding,modelId}>                                                 │
  │            cosine(q,e); SKIP when stored modelId != query modelId (model-space isolation)                                            │
  │  chunks    peek/warm decoded pool; cosine per row; best score per compartment                                                        │
  │  git       loadProjectCommitEmbeddings(db, project, modelId) -> sha -> Float32Array                                                  │
  │  primers   primers.question_embedding WHERE question_embedding_model_id = modelId                                                    │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                                                      │
                                                                      ▼
  fuseSearchLanes: sum 1/(60+rank) over the 9 lanes (equal weight), keep top 20
      │
      ▼
  ┌──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┐
  │RERANK (optional; explicit ctx_search only; never auto-search)                                                                        │
  │  model = gte-reranker-modernbert-base-f32 via Synapse (prepareReranker pins fingerprint)                                             │
  │  success -> reorder candidate pool by cross-encoder score, slice(limit)                                                              │
  │  fail / timeout / absent / prose=false -> return fused baseline unchanged                                                            │
  └──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
  ┄┄┄┄┄  COLD-POOL / BACKFILL BOUNDARY  (lane can be empty now, populated later)  ┄┄┄┄┄
    warm pool present   -> chunk vector lane searched on this call
    pool cold           -> lane skipped ([]); warmCompartmentChunkSearchPool() starts async
                           auto-search sets chunkPoolWarmOnly=true, so it never waits
    chunk rows missing  -> background true-up writes rows; a later call sees them

  (d) WHAT LIVES WHERE — mechanism / symbol -> exact shipped file

  ctx_search tool name, schema, args                      -> dist/tools/ctx-search/{constants,tools,types}.d.ts
  ctx_search execute -> unifiedSearch                     -> dist/index-ama2fw61.js  (createCtxSearchTool)
  MAX_UNIFIED_SEARCH_LIMIT = 25                           -> dist/features/magic-context/search.d.ts
  unifiedSearch / searchMessageHistory                    -> features/magic-context/search.d.ts; impl dist/index-t1k283n0.js
  fuseSearchLanes / RERANK_MODEL / rerank                 -> features/magic-context/search-rerank.d.ts; impl dist/index-t1k283n0.js
  embedText / initializeEmbedding                         -> features/magic-context/memory/embedding.d.ts
  provider classes                                        -> memory/embedding-local.d.ts, embedding-openai.d.ts, embedding-synapse.d.ts
  model identity / text-prefix recipes                    -> memory/embedding-identity.d.ts, embedding-model-match.d.ts
  embedding cache (in-process pool)                       -> memory/embedding-cache.d.ts  (TTL 60000 ms)
  memory vector storage (embedding BLOB)                  -> memory/storage-memory-embeddings.d.ts
  chunk vector storage + warm pool                        -> compartment-chunk-embedding.d.ts  (vector BLOB)
  git commit vectors                                      -> git-commits/storage-git-commit-embeddings.d.ts
  project registry / embedding config                     -> project-embedding-registry.d.ts; config/schema/magic-context.d.ts
  provider enum (no ollama kind)                          -> schema: local | openai-compatible | synapse | off
  auto-search hint path                                   -> hooks/magic-context/auto-search-*.d.ts, auto-embed-session.d.ts
  /ctx-embed operator command                             -> dist/index-ama2fw61.js  (createMagicContextCommandHandler)

  Paths are relative to package root; dist/features/magic-context/ is abbreviated where shown.

 LEGEND
  ─ │  data-plane / payload edge              ┄  boundary or background split
  ▼ ▲  arrowhead on its own row               ├ ┤ ┬ ┴ ┼ ┌ ┐ └ ┘  box junctions
  RRF  reciprocal-rank fusion                 BLOB  raw Float32 bytes stored in SQLite
  FTS  SQLite full-text (bm25)                pool  decoded vectors kept in process

 HOW TO READ THIS MAP
  • Panel (a): two flows meet only at context.db. The model's ctx_search (the upward read path)
    never embeds documents; background ingestion (bottom) fills the store ahead of time.
  • Panel (b): one numbered ctx_search call. Steps 4a-4e are lanes; (5) fuses, (6) ranks,
    (7) optionally reranks, (8) renders. Rerank never blocks a result: failure = baseline.
  • Panel (c): the vector lane in detail. Note there is no ANN index and no vector DB:
    each lane loads blobs and computes cosine in JS. Cold pools are skipped, not awaited.
  • Panel (d): every symbol above resolves to one of these shipped files.

  VERIFIED MAX WIDTH: 138 columns  (limit 140; measured with Python unicodedata.east_asian_width)
```
