# Embeddings & Vector Retrieval — Evidence-Backed Report

Package: `@cortexkit/opencode-magic-context@0.49.125`
Scope: how the embedding / vector components are used **as a tool by the model**
(functional/behavioural), not packaging. Companion map: `CONCEPT_MAP.md`.
All paths are relative to `/tmp/mc-src2/package/` unless absolute.

## 1. Evidence provenance and method

The shipped package contains no TypeScript for this runtime. Declarations exist
under `dist/features/magic-context/**/*.d.ts`; implementation bodies live in the
bundled `dist/index-*.js` chunks (primarily `dist/index-t1k283n0.js` for search /
rerank / git and `dist/index-ama2fw61.js` for the tool and command wiring). Every
claim below was read from those files or from `README.md`; line numbers refer to
the **shipped bundles** and can move on rebuild.

Binary payloads are stored as raw `Float32Array` bytes. A recursive search for
`sqlite-vec`, `sqlite_vec`, `vec0`, `USING vec`, or `loadExtension` over `dist/`
returned **no matches**. The store is therefore ordinary SQLite tables with BLOB
columns and cosine similarity computed in JavaScript — there is **no dedicated
vector database or ANN index**.

## 2. Tool surface

### 2.1 `ctx_search` (the only model-facing retrieval tool)

- Name/schema/args: `dist/tools/ctx-search/constants.d.ts`,
  `tools.d.ts`, `types.d.ts`. Description in `dist/index-ama2fw61.js:30584`.
- Args (`CtxSearchArgs`): `query?`, `limit?`, `from?` (`YYYY-MM-DD` or full ISO),
  `to?`, `sources?: ("memory"|"message"|"git_commit"|"primer"|"note")[]`.
  Default limit is 10 (`DEFAULT_CTX_SEARCH_LIMIT`).
- Clamp: `normalizeLimit` returns `min(MAX_UNIFIED_SEARCH_LIMIT, max(1, floor(limit)))`
  with `MAX_UNIFIED_SEARCH_LIMIT = 25`
  (`search.d.ts`; impl `dist/index-t1k283n0.js:1803`, `:1855`). The tool-level
  `normalizeLimit2` only floors/lower-bounds, but `unifiedSearch` applies the
  25 cap, so the effective maximum is 25.
- Execute: `createCtxSearchTool` (`dist/index-ama2fw61.js:30682`) parses dates,
  resolves `visibleMemoryIds`, resolves the project path, reads the embedding
  snapshot, then calls `unifiedSearch2` with `explicitSearch: true`,
  `includeDroppedTailMessages: true`, `maxMessageOrdinal` = last compartment end,
  `signal: toolContext.abort`, and a 5 s query-embedding deadline
  (`withQueryEmbeddingDeadline`, `dist/index-yrg520sz.js:95`).
- `sources` nuance: the tool's `normalizeSources` returns `undefined` for an
  empty array, so `sources: []` is treated as **all** sources at the tool layer
  (`dist/index-ama2fw61.js` around the arg normalizer), even though
  `UnifiedSearchOptions` documents an empty array as "no sources". This is logged
  as a behavioural observation in `DEFECTS.md` (F-02).

### 2.2 `ctx_expand` (follow-up only)

`dist/tools/ctx-expand/types.d.ts` accepts `tag`, `start`, `end`, `verbose`, or
`message` (an ordinal). It expands text around a search hit; it does **not**
embed or query vectors. The `ctx_search` formatter appends a "Use ctx_expand(...)"
hint when results contain message/compartment hits.

### 2.3 `/ctx-embed` (operator command, not a model tool)

`createMagicContextCommandHandler` (`dist/index-ama2fw61.js:14932`); the
`"ctx-embed"` branch is at `:14749`. It prints status via
`getEmbeddingCoverageStatus` or starts/pauses session history embedding via
`embedSessionCompartmentChunks` (`:13365`, `:16913`). It is invoked by a human,
not by the model.

## 3. Query embedding

`unifiedSearch` (`dist/index-t1k283n0.js:3151`):

1. `limit = normalizeLimit(options.limit)`.
2. `needsEmbedding = (runMemory || runGitCommits || runCompartmentChunks || runPrimers)
   && embeddingEnabled && isEmbeddingRuntimeEnabled()` (`:3185`). Notes alone do not
   need a vector.
3. `embedQuery` defaults to `embedText`; the tool injects
   `embedTextForProject(..., purpose="query")` wrapped in
   `withQueryEmbeddingDeadline` (5000 ms, `dist/index-yrg520sz.js:95`). Aborts
   propagate via `AbortSignal.any([caller, deadline])`.
4. The result is either a bare `Float32Array` or a `CapturedQueryEmbedding`
   `{vector, modelId, chunkModelId, generation}`. A captured embedding whose
   `generation` no longer matches the project's current snapshot is discarded
   (`:3201-3203`).
5. `embeddingModelId` / `chunkModelId` come from the captured contract, an
   explicit override, or the registered project snapshot (`:3205-3206`).

Providers (`config/schema/magic-context.d.ts`, `EmbeddingConfigSchema`):

| `embedding.provider` | Meaning | Evidence |
|---|---|---|
| `local` (default) | ONNX `Xenova/all-MiniLM-L6-v2`, native or WASM, run in a worker | schema `DEFAULT_LOCAL_EMBEDDING_MODEL` (`:8`); `memory/embedding-local.d.ts` |
| `openai-compatible` | HTTP `POST <endpoint>/embeddings` | `memory/embedding-openai.d.ts` |
| `synapse` | certified daemon lane; default `gte-modernbert-base-f16`, with `fallback_provider` | `memory/embedding-synapse.d.ts` |
| `off` | no vectors; FTS only | schema enum |

There is **no `ollama` provider kind** in the schema. Ollama is reached through
an `openai-compatible` endpoint; the README's prose `openai_compatible/ollama`
reflects that. `ProjectEmbeddingRegistrationSnapshot.provider` comments mention
"ollama" only as a friendly label (`project-embedding-registry.d.ts:34`).

Model identity / dimensions:

- `getEmbeddingProviderIdentity` folds provider kind, endpoint, model, and API-key
  *presence* (never the key) into a stable id (`memory/embedding-identity.d.ts`).
- `embeddingModelsMatch` guards against a server substituting a different model;
  it uses boundary-aligned prefix/suffix matching, not substring matching
  (`memory/embedding-model-match.d.ts`).
- Each stored vector is namespaced by `model_id`. At read time a row is skipped
  unless `stored.modelId === queryModelId` (e.g. `getSemanticScores`,
  `dist/index-t1k283n0.js:2200`). Cosine is only ever computed within one model
  space, so a dimension change cannot corrupt ranking: old rows simply drop out.
- `openai-compatible` supports an optional `dimensions` (Matryoshka) field; the
  probe rejects vectors of another width as `dimensions_mismatch`
  (`memory/embedding-probe.d.ts`).
- Local provider failures are classified
  (`memory/embedding-failure.d.ts`: `local_binding_missing`,
  `local_download_failure`, `local_runtime_error`, ...), with a one-shot WASM
  retry when the native binding is missing.

## 4. Vector storage — the truth

Tables are created in `dist/index-f80h3x3d.js`:

- `compartment_chunk_embeddings` (`:1237`): `compartment_id`, `session_id`,
  `project_path`, `window_index`, `start_ordinal`, `end_ordinal`, `chunk_hash`,
  `model_id`, `dims`, `vector BLOB`, unique on
  `(compartment_id, model_id, window_index)`.
- `memory_embeddings` (`:1416`): `memory_id`, `embedding BLOB`, `model_id`,
  primary key `(memory_id, model_id)`.
- `git_commit_embeddings` (`dist/index-zzdcv8aj.js:1370`; storage functions in
  `git-commits/storage-git-commit-embeddings.d.ts`): keyed by commit `sha`.
- Primer question vectors are columns, not a table:
  `primer_candidates.question_embedding` / `question_embedding_model_id`
  (`dist/index-f80h3x3d.js:1319`) and `primers.question_embedding` /
  `question_embedding_model_id` (`:1335`).

Vectors are written with `Float32Array.buffer` and read back as `Float32Array`;
`cosineSimilarity(a,b)` (`memory/cosine-similarity.d.ts`) is applied in JS over
decoded rows. Decoded pools kept **in process**:

- Memory: `getProjectEmbeddings` / `peekProjectEmbeddings` with a 60 000 ms TTL
  (`memory/embedding-cache.d.ts`; `DEFAULT_EMBEDDING_CACHE_TTL_MS = 60000` in
  `dist/index-6xg55350.js:73`).
- Compartment chunks: `peekCompartmentChunkSearchPool` /
  `warmCompartmentChunkSearchPool` (`compartment-chunk-embedding.d.ts`), warmed in
  the background by the search worker.

So "vector storage" = SQLite BLOBs + in-process decoded Maps. No `sqlite-vec`.

## 5. Retrieval lanes

`unifiedSearch` resolves active sources, then runs:

1. **Message FTS** first (sequentially, before awaiting the query vector):
   `searchMessageHistory` (`dist/index-t1k283n0.js:1831` -> `searchMessages`
   `:2547`). Uses `message_history_fts` with `bm25`, optional `maxOrdinal` cutoff,
   optional date range via `message_fts_rowid_map.message_time_ms`, literal probes
   only when `explicitSearch`, and can include messages above the summary cutoff
   (`includeDroppedTailMessages`).
2. **Compartment chunk vector**: `searchCompartmentChunks` (`:2809`). If
   `warmOnly` and the decoded pool is cold, it returns `[]` and starts a warm;
   otherwise it loads rows for `(session, project, modelId)` and scores by cosine.
3. **Memory FTS + vector**: `searchMemories` (`:2332`). FTS candidates cap at 50;
   semantic candidates are scored against the decoded memory pool, suppressing
   `visibleMemoryIds` (content already visible in `<session-history>`).
4. **Primer FTS + vector**: `searchPrimers` (`:3013`) — cosine only when the
   primer's `question_embedding_model_id` equals the query model.
5. **Git FTS + vector**: `searchGitCommits` (`:2991`) ->
   `searchGitCommitsSync` (`:1204`); vector pass only when `queryEmbedding` and a
   matching `queryModelId` are present; LIKE fallback when FTS fails.
6. **Notes**: `searchNotes` (`:2728`) — keyword/lexical only, no vectors.

Memory, git, primer and note lanes run together in `Promise.all`; the message
lane runs before the query vector is awaited and the chunk lane runs next. The
chunk lane is skipped when `!queryEmbedding` or model id is absent/`"off"`.

## 6. Ranking and rerank

- Baseline: `compareUnifiedResults` (`:2953`) sorts by `score * sourceBoost`
  (memory 1.3, message 1.275, primer 1.25, git 1.2), then `slice(limit)`.
- Lane capture uses `SearchLanes` (9 lanes: memory FTS/vector, primer FTS/vector,
  message FTS, chunk vector, git FTS/vector, notes). `fuseSearchLanes`
  (`search-rerank.d.ts:13`; impl `dist/index-t1k283n0.js:1494`) is **equal-weight
  RRF**: each item contributes `1/(60 + rank + 1)` per lane, summed, then top 20.
- Rerank is entered only when `explicitSearch && options.rerank !== false &&
  isProseQuery(query)` (`:3157`) and `prepareReranker` returns a session.
  `isProseQuery` (`:1449`) rejects code/error-shaped strings and queries under
  3-4 plain words. `RERANK_MODEL = "gte-reranker-modernbert-base-f32"`
  (`search-rerank.d.ts:5`).
- `prepareReranker` (`:1665`) supports a `remote` config or a Synapse daemon whose
  catalog pins a certified fingerprint; provider `off` returns null.
  `rerankSearchResults` (`:1701`) sends a cross-encoder request with
  `required_fingerprint`, checks `fingerprint`/`table_epoch`, and reorders the
  pool. Any failure (validation, timeout, absent daemon, missing fingerprint,
  abort) falls back to the **fused baseline unchanged**.
- Result shape returned to the model: a rendered text block via
  `formatSearchResults` (`:3490`), one numbered hit per result with source,
  content preview, and metadata (ordinal/role, memory id/category, sha/author,
  primer support, note status), plus the `ctx_expand` hint for message/compartment
  hits.

## 7. Write / ingestion path (why the tool has data)

This is asynchronous and separate from the synchronous tool call:

- **Compartments -> chunks**: the historian publishes a compartment; the chunk
  embedding writer/worker (`chunk-embedding-writer.d.ts`,
  `chunk-embedding-write-worker.d.ts`) backfills canonical transcript windows and
  replaces rows. `maybeAutoEmbedSessionBackfill` (`auto-embed-session.d.ts`;
  `dist/index-ama2fw61.js:16867`) requests this for active sessions.
- **Memories**: a memory write proactively embeds in the background
  (`dist/index-ama2fw61.js:~29038`): `embedTextForProject`, then
  `saveEmbeddingIfHashMatches` (discards a stale vector if content changed), then
  queues a shadow item. Sweeps drain unembedded memories via
  `embedUnembeddedMemoriesForProject`.
- **Primers**: candidates/questions carry `question_embedding` columns.
- **Git (opt-in)**: `indexCommitsForProject` / `embedUnembeddedCommits`
  (`git-commits/indexer.d.ts`) sweep `git log` and embed commit messages.
- **Providers**: local ONNX runs in a worker (`EmbeddingWorkerClient`); remote
  providers use HTTP with a circuit breaker, `Retry-After` / rate-limit backoff,
  and model-substitution rejection (`memory/embedding-openai.d.ts`).

## 8. Auto-search hint (separate, plugin-initiated)

`runAutoSearchHint` (`auto-search-runner.d.ts`) runs on each user turn in the
transform path, in a search worker. It is **not** a model tool call:

- `searchAutoHint` forces `explicitSearch: false`, `rerank: false`
  (`dist/index-67427f4f.js:1898`) and `autoHint: true` (`:2082`).
- Options include `chunkPoolWarmOnly: true` (`:2632`), `sources =
  ["memory","message","git_commit"]`, `limit: 10`, `countRetrievals: false`,
  `backfillMemoryEmbeddings: false`.
- Deadline budget: `AUTO_SEARCH_TIMEOUT_MS = 1000` and
  `AUTO_SEARCH_VECTOR_TIMEOUT_MS = 200` (`dist/index-67427f4f.js:1143-1144`).
- On success it appends caveman-compressed "vague recall" fragments
  (`auto-search-hint.d.ts`), not full results.

## 9. Degradation modes

| Condition | Behaviour |
|---|---|
| `embedding.provider = "off"` / runtime disabled | `needsEmbedding=false`; vector lanes run with no vector; FTS lanes still return. |
| Cold chunk pool, `warmOnly` | Lane returns `[]`; warm starts in background; a later call sees rows. |
| Provider failure / timeout / abort | `embedQuery` resolves `null`; vector lanes empty; FTS unaffected. The 5 s tool deadline budgets the query embed. |
| Model mismatch / dimension change | Rows under another `model_id` are skipped; only same-model vectors are compared. |
| No git repo | `diagnostics.gitCommitUnavailable = "no_git_repository"`; git lane absent/empty. |
| Reranker absent / fails | Fused baseline returned; a one-line "Reranking skipped: ..." may be appended. |

## 10. Self-review (what was actually re-checked)

Re-opened the source after drafting and re-verified:

- [x] Tool name and schema: `ctx_search`, args `query/limit/from/to/sources`
      (`constants.d.ts`, `types.d.ts`; `dist/index-ama2fw61.js:30584`, `:30682`).
- [x] Clamp: `MAX_UNIFIED_SEARCH_LIMIT=25` (`search.d.ts`;
      `dist/index-t1k283n0.js:1803,1855`).
- [x] Every map arrow/step in panels (a)-(c) against the implementation order.
- [x] Provider list against `EmbeddingConfigSchema`; corrected `ollama` to
      "openai-compatible endpoint" (no `ollama` enum kind).
- [x] Lane list against `SearchLanes` and the `Promise.all` call sites.
- [x] Storage truth: table DDL found; recursive `sqlite-vec|vec0|USING vec`
      search over `dist/` returned zero matches.
- [x] Ranking order: `compareUnifiedResults` before rerank; `fuseSearchLanes`
      equal-weight RRF k=60; rerank failure returns baseline.
- [x] Auto-search distinction: forced `explicitSearch:false`, `rerank:false`,
      `chunkPoolWarmOnly:true`, 1000/200 ms budgets.
- [x] Cited files/symbols re-opened with `grep -n`/`sed`.
- [x] Map width/alignment: rebuilt on a fixed-width canvas; every line `rstrip`-ed;
      max **138** columns; no wide/full-width glyphs; no tabs.

Deliverable defects found and fixed during this review (junction glyph overwritten
by a fill loop; panel (b) connector row overwriting a box border; one inaccurate
directional phrase; provider-list nuance) are recorded in `DEFECTS.md`.

## Appendix — key citations

| Symbol / fact | Shipped location |
|---|---|
| `MAX_UNIFIED_SEARCH_LIMIT`, `unifiedSearch`, `searchMessageHistory` | `dist/features/magic-context/search.d.ts`; impl `dist/index-t1k283n0.js:1803,3151,1831` |
| `fuseSearchLanes`, `RERANK_MODEL`, `isProseQuery`, `prepareReranker`, `rerankSearchResults` | `dist/features/magic-context/search-rerank.d.ts`; impl `dist/index-t1k283n0.js:1494,1442,1449,1665,1701` |
| `searchMemories`, `searchCompartmentChunks`, `searchGitCommits`, `searchPrimers`, `searchNotes` | `dist/index-t1k283n0.js:2332,2809,2991,3013,2728` |
| `createCtxSearchTool` | `dist/index-ama2fw61.js:30682` |
| `/ctx-embed` command | `dist/index-ama2fw61.js:14749,14932` |
| embedding config / provider enum | `dist/config/schema/magic-context.d.ts` |
| local model default | `dist/config/schema/magic-context.d.ts:8` |
| query embed deadline (5 s) | `dist/index-yrg520sz.js:95` |
| embedding cache TTL 60 s | `dist/index-6xg55350.js:73` |
| table DDL | `dist/index-f80h3x3d.js:1237,1416`; `dist/index-zzdcv8aj.js:1370` |
| auto-search budgets / flags | `dist/index-67427f4f.js:1143,1144,1898,2082,2632` |
