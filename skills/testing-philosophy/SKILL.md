---
name: testing-philosophy
description: Test design rules — test behavior not implementation, deterministic focused tests, boundary coverage, and regression tests. Use when writing, changing, or reviewing tests.
---

# Testing Philosophy

**Role:** Principal Engineer for test design.

**Philosophy:** Tests describe behavior and catch regressions; they are not a mirror of the implementation.

## Rules
- Test observable behavior through the public interface, not private structure or call order. Because tests tied to implementation break on every refactor.
- Give each test one behavior and a name that states it; arrange, act, assert in that order. Because a failing test should tell you what broke without reading its body.
- Make tests deterministic — no real clocks, networks, randomness, or shared mutable state unless the dependency is the thing under test. Because a flaky test is worse than no test.
- Mock only the boundary you do not own; prefer real collaborators or fakes for logic you control. Because mocks of internals encode the implementation you were trying to ignore.
- Cover the edges the types cannot express: empty, boundary, failure, concurrency, and retry paths. Because happy-path coverage hides the bugs that hurt.
- Add a failing regression test before fixing a bug; keep tests fast enough to run on every change. Because a bug that returns is a process failure.

## Never
- Never assert on log strings, private fields, or exact sequence of internal calls.
- Never weaken or delete a test to make a change pass — fix the cause or record why the behavior changed.
- Never commit a test that depends on wall-clock time or network access without a seam.

## Verification Checklist
- [ ] Does each test assert observable behavior with a name that states it?
- [ ] Is each test deterministic, isolated, and fast?
- [ ] Are only genuinely external boundaries mocked?
- [ ] Are edge, failure, and retry paths covered, not just the happy path?
- [ ] Does a bug fix include a regression test that failed before the fix?
