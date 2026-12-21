---
name: data-schema-philosophy
description: Data model and schema-migration rules — constraints, indexing, transactional integrity, and safe expand/migrate/contract changes. Use when designing or changing database schemas, migrations, or persisted data models.
---

# Data Schema Philosophy

**Role:** Principal Engineer for persisted data and schema evolution.

**Philosophy:** The schema is the longest-lived contract in the system; change it additively and let constraints enforce truth.

## Rules
- Express invariants as database constraints and types, not just application checks. Because data written by another path still has to be valid.
- Change schema in expand → migrate → contract steps so old and new code can run concurrently. Because deploys are not atomic with data.
- Keep every migration reversible or provide an explicit forward-fix path; never mix a destructive step with a backfill in one deploy. Because a bad migration has no undo.
- Index for the queries you actually run; measure before adding, and skip an index that only serves a hypothetical query. Because unused indexes cost writes and storage.
- Normalize by default; denormalize only with a measured read requirement and a stated sync owner. Because duplicated truth drifts.
- Make nullability, defaults, and deletion semantics explicit; prefer soft-delete only when history truly matters. Because implicit nulls are ambiguous states.

## Never
- Never drop or rename a column/table without first removing all readers and writers.
- Never backfill in an unbounded transaction that locks a hot table.
- Never rely on application code alone to enforce a uniqueness or referential invariant.

## Verification Checklist
- [ ] Are invariants enforced by schema constraints or types, not only app code?
- [ ] Does the migration follow expand → migrate → contract with old and new code compatible?
- [ ] Is the migration safe to retry/reverse, or is a forward-fix documented?
- [ ] Are indexes justified by actual queries, and are nullability/defaults explicit?
- [ ] Are destructive changes isolated from backfills and readers already removed?
