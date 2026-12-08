# Magic Context — Functional Behaviour Report

Package: `@cortexkit/opencode-magic-context@0.49.125` (MIT)
Subject: what the plugin actually does at runtime, the small core that drives
most of its value, and a self-review of this report and its concept map.

Companion files:
- `CONCEPT_MAP.md` — the full ASCII map (verified max width 82 columns).
- `DEFECTS.md` — classified defect log produced by the self-review.

---

## 1. Orientation — the one-sentence model

Magic Context is a **context-window operating system for one long-lived coding
session**. On every provider request it swaps the older half of the conversation
for a compressed, deterministic “history head”, keeps the newest turns raw,
runs a cheap hidden model in the background to summarise the raw history into
tiered compartments, and lets durable facts fall out of that same summarisation
pass into cross-session project memory. The goal is that the primary agent never
stops for a compaction pause and never loses the project’s accumulated
knowledge.

The README frames this as a “hippocampus” (capture → consolidate → recall).
That metaphor is accurate but hides the engineering: the actual product is a
**cache-aware prompt-rewriting pipeline** backed by a local SQLite store.

### Evidence provenance (important limitation)

The published package ships a *partial* `src/` tree: `src/shared` (245 files),
`src/config` (45), `src/agents` (16), `src/features/magic-context/dreamer` (2),
`src/tui`, and `src/v2/tui`. The core runtime files (`src/index.ts`,
`src/hooks/magic-context/*`, `src/features/magic-context/{transform,compartment,
storage,memory,search,...}`) are **not** in `src/`; they are shipped only as
bundled, unminified ES modules in `dist/` plus `.d.ts` files that preserve the
upstream doc comments. Unless marked otherwise, evidence below cites
`dist/<chunk>.js` (the shipped runtime) and `dist/**/*.d.ts` (the preserved
interfaces). This is logged as D-01 in `DEFECTS.md`.

`dist/index-*.js` files are content-hashed bundle chunks; the hash is stable for
this package build. `dist/index.js` is the OpenCode plugin entry.

---

## 2. Runtime entry points and hook surface

`package.json` (`main: dist/index.js`, `oc-plugin: ["server","tui"]`) and
`dist/index.js:12969` export:

```js
var plugin = { id: "opencode-magic-context", server, setup };
```

`server()` (`dist/index.js:12398`) boots config, storage, conflict detection,
RPC/TUI, the dreamer timer and the auto-update checker, then returns the OpenCode
hook object. The hooks that matter functionally:

| Hook | Where | What it does |
|---|---|---|
| `tool` | returned object `dist/index.js:12795+` | registers `ctx_reduce`, `ctx_expand`, `ctx_note`, `ctx_search`, `ctx_memory` (and dreamer-only memory tools) |
| `experimental.chat.messages.transform` | `createMessagesTransformHandler` `dist/index-ama2fw61.js:28336` → `createTransform` `:25353` | **the hot path**: history injection, tagging, drops, historian trigger, head assembly |
| `experimental.chat.system.transform` | `dist/index.js` return object | injects the “desk” guidance block and tracks system-prompt hash |
| `chat.message` | `createChatMessageHook` `dist/index-ama2fw61.js:15308` | records live model/variant/agent, shapes hidden messages |
| `event` | `createEventHook` `:15361` | usage, message updates, session deletion, provider responses |
| `tool.execute.before/after` | `:15498` | tool ownership, `ctx_reduce` observability, reclaim bookkeeping |
| `tool.definition` | `dist/index.js` return object | records tool schema/description hashes for cache-bust detection |
| `config` | `dist/index.js:12895-12968` | disables native auto-compaction (`:12909`), registers `/ctx-*` commands (`:12917`), registers hidden historian/dreamer agents, restricts primary-only tools |

The `config` hook is what makes the rest work: `disableNativeAutoCompaction`
(`dist/index.js:11982`) stops OpenCode from compacting on its own, and
`getMagicContextBuiltinCommands` (`dist/index-ncpz4s1k.js:677`) adds
`/ctx-status`, `/ctx-flush`, `/ctx-recomp`, `/ctx-wrapup`, `/ctx-dream`,
`/ctx-embed`.

---

## 3. The 80/20 core — five mechanisms

Selection rule: keep only mechanisms that run on *ordinary long-session use*
and whose removal would change the product’s defining behaviour. Everything
else is listed in §5.

### 3.1 Cache-stable context head (`m[0]` / `m[1]`)

**Problem.** Naïve context management rewrites the whole prompt every time it
compacts, which invalidates the provider’s prompt cache and makes long sessions
expensive/slow.

**What it does.** The transform prepends exactly two synthetic user messages
(`prependM0M1Messages`, `dist/index-ncpz4s1k.js:12361`):

- `m[0]` — frozen baseline: project docs, user profile, `<session-history>`
  (decayed compartments), `<project-memory>` (`renderM0`,
  `dist/index-ncpz4s1k.js:11750`).
- `m[1]` — delta: `<memory-updates>`, `<new-compartments>` (always P1),
  `<new-memories>`, `<new-user-profile>` (`renderM1WithMetadata`,
  `:12095`).

On each pass `injectM0M1` (`:12827`) calls `mustMaterialize` (`:11388`). If the
cached head is still valid it serves cached `m[0]` bytes and refreshes only
`m[1]`. If a *hard* change occurred it rebuilds `m[0]` and persists the new pair
plus snapshot markers. Hard changes are: first render, new compartment seq,
new/mutated memory, system-prompt hash change, tool-definition/tool-set change,
model change, native host compaction, project/workspace change, render-budget
epoch change (`:11400-11490`). `cacheExpired` is deliberately *not* a fold
trigger; the field’s doc comment says an expired cache never triggers a fold.

**Trigger.** Every provider request (the messages transform).

**State read/written.** `session_meta.cached_m0_bytes / cached_m1_bytes /
cached_m0_*` markers; reads `compartments`, `memories`, project docs.

**User-visible effect.** The primary model sees a stable, small prefix; the
provider keeps its cache; old history is present as readable summaries.

**Why it is #1.** This is the mechanism the README’s “no compaction pauses” and
“cache survives the whole session” promises reduce to. Without it the other
mechanisms are just summarisation.

### 3.2 Historian compartmentalisation

**Problem.** Raw history eventually exceeds the window, and native compaction
blocks the turn.

**What it does.** A hidden model (configurable cheap/local model) reads a chunk
of raw history below the protected tail and writes ordered `<compartment>`
blocks, each with four paraphrase tiers `P1..P4`, an `importance`, and (in
normal mode) facts. `runCompartmentAgent` (`dist/index-ncpz4s1k.js:18543`)
drives the child session; `runHistorianPrompt` (`:15536`) sends the prompt;
`checkCompartmentTrigger` (`dist/index-ama2fw61.js:14216`) decides when.

Trigger conditions (`:14340-14480`):
- `projected_headroom`: usage ≥ execute threshold − 2% **and** there is a
  meaningful protectable head.
- `force_band`: usage ≥ `max(85, threshold+2)` (default 85%) — bypasses the
  “no eligible head” refusal with an emergency tail scale.
- `commit_clusters`: recent commit clusters ≥ configured minimum and tail
  size ≥ budget.
- `tail_size`: unsummarised tail ≥ 3× the historian chunk budget, or chunk has
  more.
- Skips when a run is already in progress, no new raw history exists, or the
  per-run drain budget is spent.

It runs as a child session, not in the primary turn. A pass may await a bounded
join (`awaitedCompartmentRun`) under force/emergency, but ordinary turns start
it and continue.

**State.** writes `compartments` (sequence, start/end ordinals and message ids,
P1..P4, importance, episode type), `session_facts`, historian run telemetry, and
promotes eligible facts to `memories`.

**User-visible effect.** The primary model stops seeing raw old turns; they
become a chronological summary index that `ctx_expand` can reopen.

### 3.3 Deterministic decay rendering

**Problem.** If every compartment renders at full detail, the history head grows
without bound; if it renders at one fixed summary, important old work is lost.

**What it does.** At render time, not with an LLM, each compartment is assigned
a tier P1..P4 (or P5 archived) from:
- its 1-based age from newest,
- historian-emitted importance (treated as a decay rate),
- live budget pressure computed once per pass.

Implementation: `renderDecayedCompartments` (`dist/index-ncpz4s1k.js:10358`) and
the shipped `dist/hooks/magic-context/decay-curve.d.ts` constants (`H50=24`,
`D=25`, `Z1..Z4`, `TIER_COST=[0,322,109,35,20,5]`), plus
`decay-render.d.ts` for the renderer contract. The doc comment states the invariants:
age/importance monotonicity, finite demotion even at importance 100, append
stability, O(H) cost, and budget self-tuning. Same stored history always renders
the same bytes, which is what makes the cached prefix stable.

**Trigger.** Every time `m[0]` is rendered (hard fold) and every `m[1]` render
(new compartments at P1).

**State.** read-only over `compartments`; no writes.

**User-visible effect.** Old history fades gracefully instead of falling off a
cliff; the history budget is respected without another model call.

### 3.4 Cache-aware reduction (`ctx_reduce` + automatic shedding)

**Problem.** Tool outputs (test logs, file dumps) dominate token growth, and
dropping them at arbitrary moments busts the cache.

**What it does.** Every message/tool/file gets a stable §N§ tag with byte and
token accounting (`tagMessages`, `dist/index-67427f4f.js:6346`). The agent can
call `ctx_reduce` (`createCtxReduceTool`, `dist/index-ama2fw61.js:30445`) with a
range like `"3-5,8"`; the tool validates tags, refuses self-stamps and
already-compacted items, and inserts `pending_ops` rows — it does **not** mutate
the conversation. On later passes, `applyFlushedStatuses`
(`dist/index-67427f4f.js:5081`) applies queued drops to the in-memory request:
remove a tool call, keep a real-argument skeleton, or replace text with
`[dropped §N§]`. The newest tags are protected by the protection window, and
drops are materialised on cache-safe passes (the three signal sets in
`hook-handlers.d.ts`: history refresh, system-prompt refresh, pending
materialisation). With agent-driven reduction off, age-based heuristics and
optional “caveman” compression do the shedding.

**Trigger.** Agent tool call, or the postprocess heuristic pass when pressure
crosses a band.

**State.** writes `tags`, `pending_ops`, drop-mode/status; mutates the request
array only at serve time.

**User-visible effect.** Stale output disappears from the prompt, but
`ctx_expand(tag=N)` can restore it exactly; the cache is not thrashed by an
immediate drop.

### 3.5 Durable project memory (capture → inject → recall)

**Problem.** A new session normally starts with zero knowledge of the project’s
decisions and conventions.

**What it does.**
- **Capture**: in the same historian pass, emitted `<facts>` are validated and
  promoted into `memories` (`promoteSessionFactsDurable`,
  `dist/index-ge4xrxan.js:473`), with a small write taxonomy
  (`PROJECT_RULES`, `ARCHITECTURE`, `CONSTRAINTS`, `CONFIG_VALUES`, `NAMING` —
  `memory/constants.d.ts`). The agent can also write explicitly via
  `ctx_memory` (`:29191`).
- **Inject**: active/permanent memories are selected by importance and
  reinforcement recency, trimmed to an 8K-token default budget, and rendered
  into `m[0]` as `<project-memory>` (`renderMemoryBlockV2`,
  `dist/index-ncpz4s1k.js:11696`).
- **Recall**: `ctx_search` runs one query across memories, raw conversation,
  git commits, primers and notes (`unifiedSearch`,
  `dist/index-t1k283n0.js:3151`; the lane list is in
  `search.d.ts`). `ctx_expand` reopens a compartment range or a single
  message/tool call (`:28791`). `ctx_note` parks deferred intentions; smart
  notes carry a verifiable `surface_condition`.
- **Auto-recall**: on by default, a background `ctx_search` appends a compact
  “vague recall” hint to the user turn (`buildAutoSearchHint`,
  `auto-search-hint.d.ts`). This is folded into this mechanism rather than
  counted separately.

**State.** `memories`, `memory_embeddings`, `memory_mutation_log`, notes,
primers; memory changes bump the epoch/markers that make `mustMaterialize`
rebuild `m[0]`.

**User-visible effect.** A new session already knows the project; the agent can
ask “why did we…?” and get the old decision back.

### Why these five are the 80/20

Qualitatively: every ordinary request passes through 3.1, 3.2 decides when raw
history is rewritten, 3.3 decides what that rewritten history looks like, 3.4
keeps the raw tail small, and 3.5 makes knowledge survive the session boundary.
Remove any one and the product’s defining promise breaks: no cache stability →
slow/expensive; no historian → context wall; no decay → bloated head; no
reduction → fast growth; no memory → “fresh hire” again. The excluded features
(dreamer, dashboard, multi-harness, embeddings providers, smart notes, mural,
caveman) are valuable extensions but a user can run the defining workflow
without ever touching them.

No fake percentages are asserted. “80%” here means: these five are on the hot
path of normal use; the rest are optional, periodic, or host-specific.

---

## 4. End-to-end trace (one request)

Evidence line numbers are in `dist/index-ama2fw61.js` unless noted.

1. **Session resolve** (`createTransform` start, `:25353`): warm raw ordinals,
   rebase store generation, read `session_meta`, resolve cache TTL and context
   limit. Model change clears stale usage/overflow (`:25940`).
2. **Scheduler** (`:25948-25956`): `createScheduler` (`dist/index-67427f4f.js:747`)
   returns `execute` iff usage% ≥ threshold (default 65) else `defer`.
3. **Trigger** (`:26151-26175`): `checkCompartmentTrigger` (`:14216`) may set
   `compartmentInProgress`.
4. **Prepare head** (`:26185`): `prepareCompartmentInjection`
   (`dist/index-ncpz4s1k.js:10726`) rebuilds `<session-history>` on a
   cache-busting pass and records the raw trim boundary.
5. **Tag** (`:26259`): `tagMessages` assigns/reuses tags and records sizes.
6. **Apply drops** (`:26311`): `applyFlushedStatuses` mutates the request.
7. **Historian phase** (`:26392`): `runCompartmentPhase` starts/joins the
   historian; publication adds deferred refresh/materialisation signals.
8. **Postprocess** (`:26706`): `runPostTransformPhase2`
   (`dist/index-67427f4f.js:7499`) folds/serves `m[0]/m[1]`, trims raw rows,
   applies heuristic cleanup, appends nudges/auto-search hints, and persists
   usage/decisions. `injectM0M1` prepends the two synthetic messages and
   `trimToPreparedPrefix` cuts everything the newest compartment covers.

The served request is `[m[0]] [m[1]] [protected raw tail] [newest turn]`.

---

## 5. Secondary / rare features deliberately excluded from the 80/20

| Feature | Why excluded | Evidence |
|---|---|---|
| **Dreamer** (nightly consolidation: map/verify/curate/classify/retrospective/docs/primers/user profile) | Periodic, optional; disabled by default; does not run on the request hot path | `src/features/magic-context/dreamer/task-registry.ts` (`CANONICAL_DREAM_TASKS`), `src/agents/dreamer.ts` |
| **Smart notes** (`surface_condition`, outside checker) | Optional; only relevant when notes are used | `ctx_note` description, `smart-notes/` d.ts |
| **TUI sidebar / status dialog / desktop dashboard** | Presentation only; reads `context.db` | `src/tui/**`, `src/tui-compiled/**`, `src/v2/tui/**` |
| **Pi / OMP harness support** | Same core, different host adapters; not needed to understand OpenCode behaviour | `src/v2/tui`, `src/shared/harness.ts`, README |
| **Rust transform mode (`transform_mode: "rust"`, subc module)** | Alternative backend; default is TS pipeline | `createTransform` branch `deps.transformMode === "rust"`, `module-*.d.ts` |
| **Embedding providers / rerank / local ONNX model** | Search still works with FTS fallback; model download is optional | `memory/embedding-*.d.ts`, `config/schema` |
| **Git commit indexing** | Opt-in (`memory.git_commit_indexing.enabled`) | `search.d.ts`, schema |
| **Mural (image memory summary)** | Experimental, off by default | `mural/*.d.ts`, `renderM0` |
| **Caveman text compression** | Off by default; only when agent-driven reduction is off | `caveman.d.ts`, `caveman_text_compression` config |
| **Workspaces / shared memory scopes** | Multi-repo edge case | `workspaces.d.ts` |
| **Sentinels, CLI setup/doctor, auto-update, config migrations** | Operational tooling, not runtime model behaviour | README, `scripts/` references, `auto-update-checker` |
| **Compaction-off mode** | Safety/diagnostic mode (issue #266) | `compaction-off-transition.d.ts`, `transform.d.ts` |

Also out of scope: exact per-provider tokenizer calibration, SQLite WAL/busy
tuning, RPC internals, project-identity hashing, and the various sentinel
scripts documented in the README.

---

## 6. Self-review

This section records what was actually re-checked against the source after the
first draft, not a claim that the draft was correct.

### 6.1 Checks performed

1. **Arrow / step order.** Re-read `createTransform` from `:25353` to the
   `runPostTransformPhase2` call at `:26706` and confirmed the map’s
   step order: resolve → scheduler → trigger → prepare → tag → apply drops →
   compartment phase → postprocess. Scheduler is computed at `:25948`, trigger
   at `:26151`, prepare at `:26185`, tag at `:26259`, apply at `:26311`,
   compartment call at `:26392`, postprocess at `:26706`. **Pass.**
2. **Named files/symbols exist.** Verified every symbol in the map’s panel (d)
   by `grep -n`: `createTransform`, `checkCompartmentTrigger`,
   `injectM0M1`, `mustMaterialize`, `renderM0`, `renderM1WithMetadata`,
   `renderDecayedCompartments`, `runCompartmentAgent`,
   `promoteSessionFactsDurable`, `unifiedSearch`, `initializeDatabase`, and the
   five tool factories. **Pass** after correcting `runPostTransformPhase2` to
   `dist/index-67427f4f.js:7499` (it is defined in a different chunk from the
   transform).
3. **80/20 completeness.** Re-considered auto-search (on by default), dreamer,
   TUI, embeddings, and native-compaction replacement. Auto-search was initially
   omitted; it is now folded into 3.5 because it is on by default and changes
   every user turn. Dreamer/TUI/embeddings remain excluded as periodic/optional.
   **Pass.**
4. **Map width / alignment.** The first three-box layout was built by
   concatenating pre-padded strings, which double-counted offsets, produced
   142-column lines and misaligned borders. It was rebuilt on a fixed-width
   canvas; all lines were re-measured with Python `unicodedata.east_asian_width`.
   Current max width = **82** columns (limit 140). **Pass.**
5. **Abbreviations.** Every abbreviation in the map (`m[0]`, `m[1]`, `P1..P4`,
   `HARD`, `DB`, `tag`) is defined in the legend; no bare acronym remains. **Pass.**
6. **Claims vs. code.** Specifically re-checked three claims that were easy to
   get wrong:
   - “Facts are injected” — false in v2. `decay-render.d.ts` says the renderer
     **never** emits `<session_facts>`; facts are promoted to memory and render
     via `<project-memory>`. Report corrected. (D-02)
   - “Historian/transform never blocks” — too absolute. Under force/emergency
     the pass may await a publication (`awaitedCompartmentRun`,
     `compartmentPhase.justAwaitedPublication`). Wording changed to “does not
     block a *normal* pass”. (D-03)
   - “Cache TTL expiry folds the head” — false. `cacheExpired` is recorded but
     never triggers a fold (`M0HardSignals` doc comment). Report says only hard
     marker changes fold. (D-05)

### 6.2 What remains uncertain

- Exact upstream source line numbers cannot be given because the core
  TypeScript is not shipped (D-01). Bundle chunk line numbers are stable for
  this build but would change on rebuild.
- The precise moment a `pending_ops` row transitions to `status='dropped'`
  spans several storage helpers; the report describes the observable contract
  (queued, then materialised on a cache-safe pass) rather than claiming one
  call site.
- Rust transform mode and Pi/OMP adapters were only skimmed; they are excluded.

### 6.3 Result

No Critical defects. One High (evidence provenance), four Medium (v2 facts,
“never blocks”, cache-TTL wording, auto-search omission) and five Low/cleanup
items (including residual non-shipped source paths) were found and addressed in
this revision. Full detail in `DEFECTS.md`.

---

## 7. Evidence appendix (key symbols)

| Symbol | Path:line |
|---|---|
| plugin export | `dist/index.js:12969` |
| `server()` | `dist/index.js:12398` |
| `disableNativeAutoCompaction` | `dist/index.js:11982` (called `:12909`) |
| `createTransform` | `dist/index-ama2fw61.js:25353` |
| `createMessagesTransformHandler` | `dist/index-ama2fw61.js:28336` |
| `createScheduler` | `dist/index-67427f4f.js:747` |
| `checkCompartmentTrigger` | `dist/index-ama2fw61.js:14216` |
| `getProactiveCompartmentTriggerPercentage` | `dist/index-ama2fw61.js:14069` |
| `runCompartmentAgent` | `dist/index-ncpz4s1k.js:18543` |
| `startCompartmentAgent` | `dist/index-ncpz4s1k.js:20546` |
| `renderDecayedCompartments` | `dist/index-ncpz4s1k.js:10358` |
| `mustMaterialize` | `dist/index-ncpz4s1k.js:11388` |
| `renderM0` | `dist/index-ncpz4s1k.js:11750` |
| `materializeM0` | `dist/index-ncpz4s1k.js:11807` |
| `renderM1WithMetadata` | `dist/index-ncpz4s1k.js:12095` |
| `prependM0M1Messages` | `dist/index-ncpz4s1k.js:12361` |
| `injectM0M1` | `dist/index-ncpz4s1k.js:12827` |
| `tagMessages` | `dist/index-67427f4f.js:6346` |
| `applyFlushedStatuses` | `dist/index-67427f4f.js:5081` |
| `runPostTransformPhase2` | `dist/index-67427f4f.js:7499` |
| `promoteSessionFactsDurable` | `dist/index-ge4xrxan.js:473` |
| `renderMemoryBlockV2` | `dist/index-ncpz4s1k.js:11696` |
| `unifiedSearch` | `dist/index-t1k283n0.js:3151` |
| `initializeDatabase` | `dist/index-f80h3x3d.js:1171` |
| `getMagicContextBuiltinCommands` | `dist/index-ncpz4s1k.js:677` |
| Tool factories | `dist/index-ama2fw61.js:28791, 29191, 30202, 30445, 30682` |
| DB schema (tags/compartments/memories) | `dist/index-f80h3x3d.js:1177, 1211, 1383` |
| Defaults (threshold, history budget) | `dist/config/schema/magic-context.d.ts:3-7` |
