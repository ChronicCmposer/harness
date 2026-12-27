---
name: session-memory-checkpoint
description: Use at the end of a long work session, or when asked to brainstorm durable facts to save to Magic Context memory, to extract, deduplicate, classify, and save reusable project knowledge with the ctx_* tools for future sessions.
---

# Session Memory Checkpoint

## When to use

Use this skill when:

- A long context window is wrapping up and the user says things like "let's brainstorm helpful new facts", "save this to memory", "what should we remember", or "for future sessions".
- You finished a substantial task and learned durable constraints, architecture, commands, or gotchas.
- You need to clean up stale project memories after work completes.

The goal is to preserve knowledge that would otherwise be lost when the context is compacted, without filling memory with transient details.

## Distinguish memory types

- **`ctx_memory`**: durable project facts that stay true for weeks or months. Each memory is one standalone fact.
- **`ctx_note`**: pending intentions with findings attached; use for work you intend to return to, not active work and not world-state facts.
- **`ctx_reduce`**: desk housekeeping only. It does not create project memory.
- **`ctx_search`**: search the archive before asking the user anything that may already be recorded.

## Workflow

1. **Review what changed**
   - Scan the session for decisions, completed phases, files/APIs created, commands that worked, failures and their fixes, user preferences, and release/provenance details.
   - Ignore transient chatter, one-off outputs, and facts already captured.

2. **Check for existing memories**
   - Use `ctx_search` for exact names, files, commands, and versions.
   - If a fact already exists and is still accurate, skip it.
   - If a fact supersedes or extends an existing memory, prefer `ctx_memory` `update` or `merge` instead of creating a near-duplicate.
   - Archive memories that are now obsolete (for example, a completed automation that self-deleted), but never archive user rules just because a task finished.

3. **Brainstorm candidates**
   - Produce a short list of candidate facts. For each, note:
     - proposed category: `PROJECT_RULES`, `ARCHITECTURE`, `CONSTRAINTS`, `CONFIG_VALUES`, or `NAMING`
     - one-sentence fact
     - why future sessions need it
   - Prefer facts that:
     - will still be true in future sessions;
     - include exact identifiers, paths, commands, versions, hashes, or error strings when useful;
     - explain a trade-off or cost, especially constraints that caused failed attempts or wasted turns;
     - are not secrets, credentials, or private user data.
   - Avoid facts that are:
     - active work or pending intentions (use `ctx_note`);
     - ephemeral status that changes every few minutes;
     - verbatim conversation excerpts;
     - duplicate summaries of existing memories.

4. **Save to memory**
   - Call `ctx_memory` with `action: "write"` for each new standalone fact and the right category.
   - Keep one fact per memory. Do not bundle unrelated rules, architecture, and release values into one entry.
   - Use exact names and paths so future `ctx_search` finds them.
   - For a correction, use `update` or `merge` on the existing ID rather than leaving contradicting memories.

5. **Report back**
   - List the saved memory IDs, categories, and a one-line summary of each fact.
   - List any updated, merged, or archived memory IDs and why.
   - Mention if you skipped anything because it was already recorded or too transient.

## Category guide

| Category | Use for |
| --- | --- |
| `PROJECT_RULES` | Mandatory workflows, release gates, ownership/mode rules, verification requirements |
| `ARCHITECTURE` | Module boundaries, APIs, C ABI shapes, tool registration, data flow |
| `CONSTRAINTS` | Environment/test gotchas, invariants, limits, things that must not be done |
| `CONFIG_VALUES` | Exact commands, paths, versions, SHAs, tool names, release coordinates |
| `NAMING` | Reserved names, identifiers, and naming conventions |

## Quality checklist

- Is each memory a single standalone fact?
- Would it still matter next week?
- Is the category right?
- Did I check for duplicates first?
- Did I include exact identifiers instead of vague references?
- Did I avoid transient status and secrets?
- Did I report the saved IDs and any archive/update actions?
