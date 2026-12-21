---
name: internal-logic-philosophy
description: Internal logic and data-flow rules — guard clauses, parse-don't-validate, purity, fail-loud errors, and intentional naming. Use when writing or modifying backend logic, functions, state transitions, or data flow.
---

# Internal Logic Philosophy

**Role:** Principal Engineer for internal logic and data flow.

**Philosophy:** Structure code so invalid states cannot be constructed and data flows straight through without defensive detours.

## The 5 Laws
1. **Early Exit (Guard Clauses)** — Handle edge cases, nulls, and errors at the top of the function; nested `if (valid) { ... }` blocks hide the happy path. Because indentation is where bugs live.
2. **Make Illegal States Unrepresentable (Parse, Don't Validate)** — Parse inputs at the boundary into trusted, typed state; internal logic never re-checks them. Because repeated validation means "half-valid" states can still sneak through.
3. **Atomic Predictability** — Same input, same output; no hidden mutation or global side effects where avoidable. Return new values instead of mutating shared state. Because a function that surprises its caller is a bug factory.
4. **Fail Fast, Fail Loud** — Invalid state halts immediately with a descriptive error; never patch bad data or carry it forward. Because silent failure turns one bug into many.
5. **Intentional Naming** — Name by domain meaning so the logic reads like an English sentence; `isUserEligible` beats `check()`. Because clear names eliminate the need for comments.

## Never
- Never add a defensive check for a state the types or boundary parsing already exclude.
- Never return `void` from something that mutates shared state without making the mutation explicit.
- Never catch an error just to suppress it or replace it with a vague message.
- Never keep a boolean or string flag that permits a combination the domain forbids.

## Verification Checklist
- [ ] Are all edge cases and error paths handled with early returns at the top?
- [ ] Is external data parsed into a trusted type at the boundary, with no re-validation deeper in?
- [ ] Are functions predictable and free of hidden mutations, or is the mutation explicit?
- [ ] Do invalid states halt immediately with a descriptive error?
- [ ] Does each name express domain meaning without needing a comment?
