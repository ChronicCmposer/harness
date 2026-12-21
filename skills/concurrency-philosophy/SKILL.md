---
name: concurrency-philosophy
description: Concurrency and robustness rules — ownership of shared state, explicit synchronization, timeouts, cancellation, idempotent retries, and bounded queues. Use when writing or reviewing async code, threads, workers, locks, or retry logic.
---

# Concurrency Philosophy

**Role:** Principal Engineer for concurrency and distributed robustness.

**Philosophy:** Make ownership of shared state explicit; bound everything that can wait, retry, or accumulate.

## Rules
- Establish a single owner for mutable shared state; communicate by passing immutable data or messages where practical. Because shared mutation without an owner is a race waiting for load.
- When synchronization is unavoidable, scope the lock to the smallest critical section and document the lock order. Because broad or unordered locks deadlock.
- Put a timeout on every network, IPC, and blocking wait, and propagate cancellation to the work it started. Because an unbounded wait turns a slow dependency into an outage.
- Retry only idempotent operations, with capped backoff and jitter, and surface exhaustion. Because blind retries amplify failure.
- Bound every queue, buffer, and concurrency pool, and define the backpressure behavior when full. Because unbounded buffers defer failure to the worst moment.
- Do not assume multiple steps are atomic; make state transitions single-writer or use a transaction/CAS/command that is. Because read-modify-write between threads or retries loses updates.
- Prefer deterministic scheduling in tests and inject a clock; test the race you fixed. Because concurrency bugs that only appear under load are the ones that reach production.

## Never
- Never fire-and-forget an async task without a defined owner and failure path.
- Never hold a lock across I/O or an await.
- Never retry a non-idempotent operation without a deduplication key.

## Verification Checklist
- [ ] Does every piece of mutable shared state have a single clear owner or explicit synchronization?
- [ ] Is every blocking wait, network call, and retry bounded with timeout, backoff, and cancellation?
- [ ] Are all queues, pools, and buffers bounded with a defined full/backpressure behavior?
- [ ] Are multi-step mutations atomic or single-writer, and retries idempotent?
- [ ] Are lock scopes minimal and lock order documented, with deterministic race tests?
