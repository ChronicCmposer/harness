# Defect Log — Embeddings & Vector Retrieval Map/Report

Produced by the self-review in `REPORT.md` §10. Severity definitions:

- **Critical** — would make the deliverable wrong about core behaviour.
- **High** — materially incomplete/misleading core explanation, or a real severe
  functional risk.
- **Medium** — accuracy/coverage gap, or a real but bounded behavioural risk.
- **Low** — cosmetic, wording, or minor behavioural nuance.

Two tables: **D-*** = defects in this deliverable (all fixed before shipping);
**F-*** = genuine behavioural observations/risks in the plugin found while
reading. F-rows are observations, not requests to change the deliverable.

---

## A. Deliverable defects (self-review, all fixed)

| ID | Severity | Category | Description | Evidence | Remediation | Status |
|---|---|---|---|---|---|---|
| D-01 | Low | Map layout | Panel (a) merge junction `┬` was overwritten by the horizontal fill loop, leaving a bar with no downward junction and a floating arrow. | Python builder set `line[70]="┬"` before `for i in 33..101: line[i]="─"`. | Reordered: fill first, then stamp `┬`; re-rendered and verified. | Fixed |
| D-02 | Low | Map layout | Panel (b) connector rows were indexed one too low after the parallel-lane box (6 inner lines), overwriting the box's bottom-left corner and border. | Box top=15, 6 lines => bottom=22; connector was written at row 22. | Shifted stem/arrow/`[5]`/`[6]`/`[7]`/`[8]` down one row; border now continuous. | Fixed |
| D-03 | Low | Wording | Panel (a) note called the read path "right-to-left", which does not describe the upward store->model flow. | `CONCEPT_MAP.md` draft. | Reworded to "the upward read path". | Fixed |
| D-04 | Medium | Accuracy — provider list | The task brief listed `ollama` as a provider. The shipped schema has no `ollama` provider kind; Ollama is reached via an `openai-compatible` endpoint. | `dist/config/schema/magic-context.d.ts` `EmbeddingConfigSchema.provider` = `local|openai-compatible|synapse|off`; only registry status comments mention "ollama". | Map panel (a) and REPORT §3 now state `openai-compatible` and explicitly note Ollama is reached that way; panel (d) records "no ollama kind". | Fixed |

**Deliverable severity counts:** Critical 0 · High 0 · Medium 1 · Low 3 · total 4.

---

## B. Genuine plugin behavioural observations / risks

| ID | Severity | Category | Description | Evidence | Impact / remediation for users | Status |
|---|---|---|---|---|---|---|
| F-01 | Medium | Performance | Every vector lane is a full scan of decoded vectors with JS cosine; there is no ANN index or vector extension. Large memory/commit corpora make each `ctx_search` O(N) per lane. | `searchCompartmentChunks` loops rows computing `cosineSimilarity` (`dist/index-t1k283n0.js:2809+`); `getSemanticScores` iterates all memories (`:2200+`); `searchGitCommitsSync` iterates all commit vectors (`:1204+`); no `sqlite-vec/vec0` in `dist/`. | Acceptable at project scale; very large projects may see latency. No mitigation in shipped code (Needs verification at scale). | Open observation |
| F-02 | Low | Tool semantics | At the tool layer, `sources: []` is normalized to `undefined`, which means "search all sources", while `UnifiedSearchOptions` documents an empty array as "no sources enabled -> []". A caller expecting "none" gets "all". | Tool `normalizeSources`: `return sources.length === 0 ? undefined : result` (`dist/index-ama2fw61.js`, ctx-search wiring); `resolveSources(undefined)` returns all five (`dist/index-t1k283n0.js:3083`). | Documented behavior; no correctness bug for normal use, but a surprising edge. | Open observation |
| F-03 | Low | Ranking | Baseline results are sliced to `limit` before rerank, but the rerank pool is the fused lanes (top 20) and `rerankSearchResults` returns `pool.map(...).slice(0, limit)`. If the fused pool is shorter than `limit`, the reranked reply can contain fewer rows than the pre-rerank baseline. | `unifiedSearch` slices to `limit` (`:3239`); rerank returns pool slices (`:1701+`). | Cosmetic/edge; typical pools exceed `limit`. | Open observation |
| F-04 | Medium | Degradation | A query-embedding timeout or provider failure resolves to `null`; vector lanes silently return no results while FTS continues. The model is not told that semantic recall was unavailable, only that fewer/no hidden results exist. | `embedQuery(...).catch(() => null)` (`:3186`); deadline 5 s `withQueryEmbeddingDeadline` (`dist/index-yrg520sz.js:95`); lane skip on missing vector. | First local ONNX call can exceed 5 s on a cold model download, silently yielding keyword-only results for that call. No user-visible semantic-loss flag. | Open observation |
| F-05 | Medium | Model change | Vectors are namespaced by `model_id`; after changing the embedding model, all existing vectors under the old id are skipped until background backfill re-embeds them. Semantic recall is reduced during that window with no hard error. | `getSemanticScores` skips `memoryEmbedding.modelId !== queryModelId` (`:2200+`); registration/backfill in `project-embedding-registry.d.ts`. | Expected migration behaviour; users may perceive "search got worse" after a model switch. | Open observation |

**Plugin severity counts:** Critical 0 · High 0 · Medium 3 · Low 2 · total 5.

---

## C. Not defects (explicitly checked)

- `sqlite-vec` / `vec0` / ANN absence is **not** a defect: the design intentionally
  stores BLOB vectors and scans with cosine; the map reports this truthfully.
- `off` -> FTS-only, cold-pool skip, missing git repo, and rerank fallback are all
  deliberate, documented degradation paths, not bugs.
- No `ollama` provider kind is a schema fact (Ollama via `openai-compatible`), not
  an omission.
