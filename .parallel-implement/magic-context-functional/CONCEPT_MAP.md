# Magic Context — ASCII Concept Map

This map is a guided tour of `@cortexkit/opencode-magic-context@0.49.125`, the
OpenCode plugin that keeps one session running indefinitely by managing its own
context window and by accumulating durable project memory. It is written for a
newcomer: read top to bottom. The first panel is the whole system in one glance;
the second traces one model request end to end; the third zooms into the single
most important mechanism (the cache-stable `m[0]` / `m[1]` context head); the
last panel maps mechanisms to source files.

Legend (all terms reappear in the report):

- `m[0]` — the frozen "baseline head" prepended as the first synthetic user
  message: project docs + user profile + `<session-history>` + `<project-memory>`.
- `m[1]` — the small "delta head" prepended after `m[0]`: new compartments,
  new memories, memory updates since the baseline was frozen.
- `P1..P4` — the four paraphrase tiers a compartment can render at; `P5` =
  archived (omitted). Tier choice is deterministic (age + importance + budget).
- `HARD` — a pass that legitimately rebuilds the cached prefix (new
  compartment/memory, system/tool/model change, explicit flush/force). Only a
  HARD pass may rewrite `m[0]`.
- `history` — raw conversation turns not yet folded into a compartment.
- `historian` — the hidden background model that writes compartments.
- `DB` — `context.db`, the shared CortexKit SQLite store.
- `tag` — a stable §N§ handle assigned to every message/tool output.

```text
  ┌──────────────────────────────────────────────────────────────────┐
  │                  (a) BIG PICTURE — LAYERED VIEW                  │
  └──────────────────────────────────────────────────────────────────┘

  HOST: OpenCode server plugin
  ┌──────────────────────────────────────────────────────────────────┐
  │  server() registers hooks + the five ctx_* tools                 │
  │  experimental.chat.messages.transform  ◄── hot path              │
  └─────────────────────────────────┬────────────────────────────────┘
                                    │ every provider request
                                    ▼
  ┌──────────────────────────────────────────────────────────────────┐
  │  L1  TRANSFORM PIPELINE  createTransform()                       │
  │  usage → scheduler → trigger → tag → drop → fold/serve           │
  └─────────┬───────────────────────┬───────────────────────┬────────┘
            │                       │                       │
            ▼                       ▼                       ▼
  ┌──────────────────┐    ┌──────────────────┐    ┌──────────────────┐
  │ L2 CACHE HEAD    │    │ L3 HISTORY       │    │ L4 MEMORY        │
  │ m[0] frozen      │◄─  │ compartments     │    │ facts→memory     │
  │ m[1] delta       │    │ session facts    │    │ project-mem      │
  └─────────┬────────┘    └─────────┬────────┘    └─────────┬────────┘
            └───────────────────────┬───────────────────────┘
                                    ▼
  ┌──────────────────────────────────────────────────────────────────┐
  │  L5  context.db (SQLite): tags, pending_ops, compartments,       │
  │  memories, notes, primers, session_meta, embeddings, ...         │
  └──────────────────────────────────────────────────────────────────┘

  HIDDEN MODELS (historian / dreamer) run as child sessions off the
  primary's critical path; their publications wake L2/L3 next pass.


┌──────────────────────────────────────────────────────────────────────────────┐
│            (b) PRIMARY FLOW — ONE MODEL REQUEST, NUMBERED                    │
└──────────────────────────────────────────────────────────────────────────────┘

  ┌─ TRIGGER: OpenCode is about to build a provider request ──────────────────┐
  │  hook: experimental.chat.messages.transform(messages)                    │
  └───────────────────────────────────┬──────────────────────────────────────┘
                                      ▼
  [1] RESOLVE SESSION
      session meta row, project identity, context limit, cache TTL.
      Model change? clear stale per-model usage/overflow state.
      state: session_meta, contextUsage.
                                      │
                                      ▼
  [2] SCHEDULER DECISION  createScheduler()
      usage% >= execute threshold (default 65%) ? "execute" : "defer".
      "defer" means: do NOT rewrite the cached prefix this pass.
      state: none (pure); decides cache-busting permission.
                                      │
                                      ▼
  [3] COMPARTMENT TRIGGER  checkCompartmentTrigger()
      fire historian if ANY: usage >= threshold-2% (projected_headroom),
      >= max(85, threshold+2) (force_band), commit clusters, or tail > 3x
      budget. Skips if a run is active or no new raw history exists.
      state: session_meta.compartment_in_progress = true.
                                      │
                                      ▼
  [4] PREPARE HISTORY HEAD  prepareCompartmentInjection()
      HARD pass? rebuild <session-history> from DB and note which raw rows
      to trim. Otherwise reuse the cached baseline boundary.
      state: in-memory pending injection (no DB write yet).
                                      │
                                      ▼
  [5] TAG EVERY ITEM  tagMessages()
      Assign/reuse §N§ tags for messages, tool calls, files; record byte and
      token sizes; attach owner ids. Also strips structural noise and replays
      prior reasoning/caveman removals.
      state: tags table, tagger heap cache.
                                      │
                                      ▼
  [6] APPLY QUEUED REDUCTIONS  applyFlushedStatuses()
      For tags already marked "dropped" (by ctx_reduce or age heuristics),
      mutate this request's messages: drop tool output, keep skeleton, or
      replace text with "[dropped §N§]". Newest tags are protected.
      state: in-memory message array only (DB status already set).
                                      │
                                      ▼
  [7] RUN / JOIN HISTORIAN  runCompartmentPhase()
      If triggered, start the hidden historian on a child session; if a run
      was just awaited, adopt its publication. Never blocks the primary on a
      normal pass.
      state: compartments, session_facts, memories (on publish).
                                      │
                                      ▼
  [8] ASSEMBLE + PERSIST HEAD  runPostTransformPhase2() → injectM0M1()
      mustMaterialize()?  yes → rebuild m[0] (HARD fold) and render m[1]=empty
                          no  → serve cached m[0], refresh only m[1] delta
      Prepend m[0], m[1]; cut raw rows covered by the newest compartment;
      append nudges / auto-search hints; persist usage + decisions.
      state: cached_m0_bytes, cached_m1_bytes, session_meta, decisions.
                                      │
                                      ▼
  ┌─ served request = [m[0]] [m[1]] [protected raw tail] [newest user turn] ─┐
  │  primary model answers; its prompt prefix is unchanged vs the last turn  │
  └──────────────────────────────────────────────────────────────────────────┘


┌──────────────────────────────────────────────────────────────────────────────┐
│        (c) ZOOM — THE ONE MECHANISM THAT MATTERS: FOLD vs SERVE             │
└──────────────────────────────────────────────────────────────────────────────┘

  mustMaterialize(): is the cached head invalid?
    first render ............ yes, reason "first_render"
    new compartment ......... maxCompartmentSeq changed        (HARD)
    new/mutated memory ...... maxMemoryId / maxMutationId      (HARD)
    system prompt changed ... systemHash changed               (HARD)
    tool defs changed ....... toolDefinitionsHash changed      (HARD)
    model changed ........... modelKey changed                 (HARD)
    native /compact ......... hostCompaction newer             (HARD)
    docs/profile/budget ..... render config epoch changed      (HARD)
    otherwise ............... NO → serve cached pair

        ┌──────────────────────── DECISION ────────────────────────┐
        │                                                          │
   HARD │                                                    SOFT  │
        ▼                                                          ▼
  ┌───────────────────────────┐                      ┌───────────────────────────┐
  │ FOLD (rebuild prefix)     │                      │ SERVE (keep cache)        │
  │ materializeM0():          │                      │ replay cached m[0] bytes  │
  │  docs + user-profile      │                      │ softRefreshCachedM1():    │
  │  + decayed compartments   │                      │  new compartments (P1)    │
  │  + project-memory         │                      │  + new-memories           │
  │ render m[1] = empty       │                      │  + memory-updates         │
  │ persist both + markers    │                      │  update only m[1]         │
  └─────────────┬─────────────┘                      └─────────────┬─────────────┘
                │                                                  │
                └──────────────────────┬───────────────────────────┘
                                       ▼
                  prepend exactly 2 synthetic user messages:
                  message[0] = m[0]        message[1] = m[1]
                                       │
                                       ▼
                  drop raw rows <= newest compartment end id
                  (the "protected tail" stays raw and untouched)

  WHY: providers bill and cache the prompt by prefix. Rewriting m[0] on every
  turn would bust the cache each turn. Magic Context rewrites m[0] only when
  the change is unavoidable (HARD); everything else rides in m[1] or waits for
  the next natural HARD pass. Reduction and historian output are likewise
  deferred to cache-safe passes. This is the "cache-stable layout".


┌──────────────────────────────────────────────────────────────────────────────┐
│                    (d) WHAT LIVES WHERE (MECHANISM → SOURCE)                 │
└──────────────────────────────────────────────────────────────────────────────┘

  MECHANISM                    PRIMARY SYMBOLS / FILES
  ───────────────────────────  ───────────────────────────────────────────────
  Plugin entry + hook surface  dist/index.js:12969 (plugin export; upstream
                               src/index.ts is NOT shipped); server()
                               dist/index.js:12398; scheduler
                               createScheduler dist/index-67427f4f.js:747
  Transform hot path           createTransform dist/index-ama2fw61.js:25353;
                               createMessagesTransformHandler :28336
  History trigger              checkCompartmentTrigger :14216;
                               getProactiveCompartmentTriggerPercentage :14069
  Cache head / fold            injectM0M1 dist/index-ncpz4s1k.js:12827;
                               mustMaterialize :11388; renderM0 :11750;
                               renderM1WithMetadata :12095
  Decay rendering              renderDecayedCompartments :10358;
                               dist/hooks/magic-context/decay-curve.d.ts
                               (P1..P5, H50/D/Z1..Z4); decay-render.d.ts
  Historian                    runCompartmentAgent :18543;
                               runHistorianPrompt :15536; prompt:
                               src/agents/magic-context-prompt.ts
  Tagging + drops              tagMessages dist/index-67427f4f.js:6346;
                               applyFlushedStatuses :5081;
                               ctx_reduce tool dist/index-ama2fw61.js:30445
  Memory capture + inject      promoteSessionFactsDurable
                               dist/index-ge4xrxan.js:473;
                               renderMemoryBlockV2 ncpz4s1k:11696
  Tools                        ctx_expand :28791, ctx_memory :29191,
                               ctx_note :30202, ctx_reduce :30445,
                               ctx_search :30682 (index-ama2fw61.js)
  Search                       unifiedSearch dist/index-t1k283n0.js:3151
  Schema / storage             initializeDatabase dist/index-f80h3x3d.js:1171
  System prompt guidance       buildMagicContextSection,
                               src/agents/magic-context-prompt.ts
```

## How to read this map

Start at panel (a) to see the five layers, then follow panel (b) once from top
to bottom; that is exactly the order of operations inside a single
`experimental.chat.messages.transform` call. Panel (c) is the load-bearing idea:
most turns take the right-hand "SERVE" branch, and the left-hand "FOLD" branch
happens only when something genuinely invalidates the cached prompt prefix.
Panel (d) tells you which exported symbol or bundled chunk implements each box.

Verified display width: max line width = 82 columns (hard limit 140).
