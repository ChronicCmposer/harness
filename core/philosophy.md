## Code Philosophy - MANDATORY

Before writing or modifying any code — or writing a plan or review that specifies a design — you MUST:

1. **Load the core philosophy** with the `skill` tool: **`code-philosophy`** (priority ladder, rigor tiers, tie-breakers, prohibitions, stop triggers, verification gate).

2. **Load every domain overlay that matches the task**:
   - Internal logic / data flow → `internal-logic-philosophy`
   - APIs / contracts / events / CLIs → `api-contracts-philosophy`
   - Data models / schemas / migrations → `data-schema-philosophy`
   - Tests → `testing-philosophy`
   - Concurrency / async / retries / robustness → `concurrency-philosophy`
   - UI / frontend / styles → `frontend-philosophy`

   Multiple overlays may apply; load all that do.

3. **Read the neighborhood** — match the surrounding code and any repo design doc. A repo's design doc (`DESIGN.md`, `docs/design.md`) overrides overlay specifics.

4. **Implement** following the loaded philosophy; state the accepted trade-off in one line for any non-obvious choice.

5. **Verify** against the core gate and each loaded overlay's checklist BEFORE completing; fix and re-walk any failure.

6. **Refactor if needed** — if code violates any principle, fix it before proceeding.

This is NOT optional. These philosophies define how code must be written in this project.
