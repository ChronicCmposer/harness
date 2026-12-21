---
name: api-contracts-philosophy
description: API and contract design rules — explicit contracts, versioning, backward compatibility, idempotency, stable errors, and narrow interfaces. Use when designing or changing HTTP/RPC APIs, CLI interfaces, events, or any shared contract.
---

# API Contracts Philosophy

**Role:** Principal Engineer for API and contract boundaries.

**Philosophy:** A contract is a promise; make it explicit, small, and hard to break by accident.

## Rules
- Name what the caller gets, not how it is implemented — request/response shapes and error semantics belong in a declared contract. Because consumers depend on behavior, not internals.
- Version or extend before you break; additive changes first, a deprecation window for removals. Because an unannounced break is an outage.
- Make mutations idempotent or document why they are not; accept retries safely. Because clients retry on timeouts.
- Validate at the trust boundary and reject with a stable, machine-readable error carrying context to act on. Because generic failures force guesswork.
- Return errors to the layer with context to handle them; never leak stack traces, secrets, or internal types. Because a contract that exposes internals becomes impossible to change.
- Keep interfaces narrow and resources coarse enough to evolve independently; paginate or bound every unbounded list. Because open-ended shapes freeze your internals.

## Never
- Never change the meaning of an existing field or status code.
- Never add a required input without a default or a migration path.
- Never expose database rows or internal model objects as the API shape.

## Verification Checklist
- [ ] Is the contract explicit, with request, response, and error semantics declared?
- [ ] Are all changes backward compatible, or versioned with a deprecation path?
- [ ] Are mutations safe to retry, or is non-idempotency documented?
- [ ] Do inputs get validated at the boundary and errors stay stable and non-leaking?
- [ ] Is the interface narrow, and are all unbounded collections paginated or bounded?
