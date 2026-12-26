---
status: complete
phase: 5
updated: 2026-12-22
---

# Implementation Plan — Slim `core/harness_cli` test dependency closure

## Goal
Reduce `core/harness_cli` test link cost by splitting `python_eval`, `harness_cli`, and `framework` at Bazel/Rust crate boundaries so only the session and end-to-end paths link the full framework plus `python_eval`/libpython.

Each phase fits in one context window and ends with implementation verification, review, defect classification, and defect-log update. Before editing, each phase loads its listed skills and follows the repository's no-comments, ownership/mode, and no-unrequested-commit rules. An open Critical or Major defect blocks the next phase. Do not commit, tag, push, publish, deploy, or restart live services unless the user explicitly asks.

## Context & Decisions
| Decision | Rationale | Source |
|----------|-----------|--------|
| Split dependencies at Bazel `rust_library`/Rust crate boundaries, not merely into modules inside one crate | Bazel target dependencies determine which rlibs and native static libraries enter a test link; moving code between modules inside `harness_cli_lib` leaves the full dependency closure in place | `core/harness_cli/BUILD.bazel`, observed `harness_cli_lib` deps |
| Extract `PythonEvalConfig` into a pure-Rust `python_eval_config` target and preserve `python_eval::PythonEvalConfig` via re-export | `harness_cli::config` needs only the small timeout/output-cap configuration type, while `python_eval` pulls `cpython_native`/`libpython3.15.a` | `core/tools/python_eval/src/lib.rs`, `core/harness_cli/src/config.rs` |
| Split `harness_cli` into a non-session core and a session/app layer, keeping an umbrella `harness_cli` crate for existing public paths and the binary | Only `session.rs`, `session_test`, and `e2e_test` need full `framework` plus `python_eval`; the other eight tests exercise only core modules | `core/harness_cli/src/lib.rs`, `core/harness_cli/src/session.rs`, `core/harness_cli/tests/` |
| Separate session-neutral CLI parsing/help/version dispatch from the session callback, with the umbrella crate retaining `harness_cli::{run,run_main}` | Allows `cli_test` to exercise `parse`, `USAGE`, `run`, and version formatting without linking the session crate; preserves the external facade | `core/harness_cli/src/cli.rs`, `core/harness_cli/tests/cli_test.rs` |
| Extract `framework_core` with the pure cancellation, error/redaction, endpoint/model config, wire, and message/tool/stat metadata types; full `framework` re-exports them and keeps transport/tokenizer/context/prompt | `harness_cli` core modules and eight light tests use only these pure types, so they can avoid static curl/OpenSSL and tokenizer assets | `core/framework/src/lib.rs`, `core/framework/src/config.rs`, `core/framework/src/error.rs`, `core/framework/src/types.rs`, `core/framework/src/wire.rs`, `core/framework/src/cancel.rs` |
| Keep `ContextBudget` in the full framework; validate the equivalent budget invariants in `harness_cli` config and construct `framework::ContextBudget` only in the session layer | Avoids dragging `context`/`prompt`/`tokenizer` into `framework_core` solely for a small budget validator; document the intentionally duplicated small validation and cover it with config tests | `core/framework/src/budget.rs`, `core/framework/src/context.rs`, `core/harness_cli/src/config.rs` |
| `session_test` and the binary remain full heavy links because they execute real `python_eval` and full framework behavior; `e2e_test` is split into black-box subprocess coverage plus in-process coverage moved to the heavy session suite | The heavy behavior is a real contract; removing unnecessary duplicate heavy links is the remaining win | `core/harness_cli/tests/session_test.rs`, `core/harness_cli/tests/e2e_test.rs` |
| Preserve public Rust import paths where practical and verify all existing deterministic tests still pass | Refactoring must not change CLI, config, framework, or tool behavior | `core/harness_cli/README.md`, existing test suites |
| Verification includes dependency-closure queries for light tests | Proves the restructuring actually removed `cpython_native`/libpython and curl/OpenSSL rather than only renaming targets | `bazel query 'deps(...)'` checks in Phases 3–5 |
| New repo files/directories use owner `999:992`, directories `0770`, files `0660`; all Rust/Starlark sources stay comment-free | Repository project rules | Existing repository conventions |

## Phase 1: Extract `python_eval_config` [DONE]
Implementation skills to load before editing: `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.

- [x] **1.1 Load the listed skills and inspect `python_eval` boundaries**: read `core/tools/python_eval/src/{lib,tool,worker}.rs`, its tests, and `BUILD.bazel`; identified the complete public surface of `PythonEvalConfig`, constants, defaults, and validation callers.
- [x] 1.2 Created `core/tools/python_eval/src/config.rs` containing the pure `PythonEvalConfig` type, `SUPPORTED_VERSION`, timeout/output-cap defaults, constructor/default behavior, and config-only validation while preserving existing values and error behavior; Rust source is comment-free.
- [x] 1.3 Added a `rust_library` target `//core/tools/python_eval:config` (crate name `python_eval_config`, no `cpython_native`, framework, or FFI deps) to `core/tools/python_eval/BUILD.bazel`; the full `//core/tools/python_eval:python_eval` target depends on it and re-exports `PythonEvalConfig`/`SUPPORTED_VERSION`/`DEFAULT_TIMEOUT`/`DEFAULT_OUTPUT_CAP_BYTES` so existing `python_eval::...` imports and all existing tool tests remain unchanged.
- [x] 1.4 Added `//core/tools/python_eval:config_test` covering defaults, constructor, and validation behavior; verified the new target has no CPython/native-library dependencies with `bazel query 'deps(//core/tools/python_eval:config)'`.
- [x] 1.5 Verified and reviewed: ran focused `python_eval` tests and Starlark lint, reviewed re-exports, error messages, comment-free sources, and file ownership/modes; recorded no defects under loop Phase 8 (`D-08-NN` scope).

### Phase 1 verification evidence (2026-12-22)
- `bazel test //core/tools/python_eval:config_test //core/tools/python_eval:basic_semantics_test //core/tools/python_eval:tool_test //core/tools/python_eval:timeout_poison_test //core/tools/python_eval:restriction_timeout_test --nocache_test_results --jobs=2 --test_output=errors` → `Executed 5 out of 5 tests: 5 tests pass.`
- `bazel query 'somepath(//core/tools/python_eval:config, //core/tools/python_eval:cpython_native)'` and `somepath(..., //third_party/cpython:libpython)` → `Empty results`; `deps(//core/tools/python_eval:config)` project nodes contain only `config` and `src/config.rs`.
- Full `python_eval` still links `cpython_native`/libpython and exposes the same config re-exports; comment scan clean; ownership/modes `999:992`, directories `0770`, files `0660`; no `WORKSPACE`; no commits/tags/pushes/deploys/service restarts.
- Resumed verification (2026-12-25): the former focused `python_eval` test targets are covered by the pre-existing consolidated `//core/tools/python_eval:python_eval_suite_test`; `bazel test //core/tools/python_eval:config_test //core/tools/python_eval:python_eval_suite_test //tools/lint/starlark:no_comments --nocache_test_results --jobs=1 --test_output=errors` → `Executed 3 out of 3 tests: 3 tests pass.`; config target `deps` contains only `//core/tools/python_eval:config` and `//core/tools/python_eval:src/config.rs` (excluding tool/implicit deps), and `somepath` to `cpython_native`, `libpython`, and `//core/framework:framework` → `Empty results`; ownership/modes for `BUILD.bazel` and `src/lib.rs` restored to `999:992`/`0660` (`D-08-01`, Closed/Fixed).

## Phase 2: Split `harness_cli` core from session/app [DONE]
Implementation skills to load before editing: `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.

- [x] **2.1 Load the listed skills and map the split**: inspected `core/harness_cli/BUILD.bazel`, `src/lib.rs`, `src/cli.rs`, `src/config.rs`, `src/session.rs`, and every test import; defined core modules (`cli`, `config`, `editor`, `input`, `keys`, `render`, `signal`, `stats`, `theme`, build info) versus session/app (`session`).
- [x] 2.2 Created `harness_cli_core` with its own crate root/build-info wiring and the non-session modules; changed `config.rs` to import `python_eval_config::PythonEvalConfig` and depend on `//core/tools/python_eval:config` instead of full `python_eval`; made `cli.rs` session-neutral via `run_with_session`/`run_main_with_session` callbacks while leaving public facade behavior unchanged.
- [x] 2.3 Created `harness_cli_session` containing `session.rs` and depending on `harness_cli_core`, full `//core/framework:framework`, and full `//core/tools/python_eval:python_eval`; kept `harness_cli_lib` as the umbrella crate re-exporting core modules, `session`, and session-wired `run`/`run_main`; binary remains on `:harness_cli_lib`.
- [x] 2.4 Retargeted the eight non-session tests (`cli_test`, `config_test`, `theme_test`, `render_test`, `stats_test`, `input_test`, `editor_test`, `vim_test`) to depend on `harness_cli_core` (and required direct lightweight deps) instead of `harness_cli_lib`; kept `session_test` and `e2e_test` on the umbrella/session path; updated imports only where the crate split required it.
- [x] 2.5 Verified behavior and dependency removal: ran `bazel test //core/harness_cli/... --nocache_test_results` and `bazel query 'somepath(//core/harness_cli:<light_test>, //third_party/cpython:libpython)'`/`//core/tools/python_eval:python_eval` for all eight light tests; reviewed comment-free sources and ownership/modes; recorded no defects under loop Phase 9 (`D-09-NN` scope).

### Phase 2 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 10 out of 10 tests: 10 tests pass.` (`cli_test`, `config_test`, `e2e_test`, `editor_test`, `input_test`, `render_test`, `session_test`, `stats_test`, `theme_test`, `vim_test`).
- For all eight light tests, `bazel query 'somepath(<light_test>, <dest>)'` → `Empty results` for `//third_party/cpython:libpython` and `//core/tools/python_eval:python_eval`; heavy `session_test`/`e2e_test`/`harness_cli` retain `harness_cli_session`/`python_eval`/libpython reachability.
- `bazel-bin/core/harness_cli/harness_cli --help` / `--version` / `--nope` retained exit `0`/`0`/`2` behavior; Starlark no-comments lint passed; comment-free sources, `999:992` ownership with `0770`/`0660` modes, no `WORKSPACE`, clean `git diff --check`.

## Phase 3: Extract `framework_core` and remove full framework from light tests [DONE]
Implementation skills to load before editing: `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `testing-philosophy`. Review skill: `code-review`.

- [x] **3.1 Load the listed skills and audit framework types**: inspected `core/framework/src/{lib,cancel,error,config,types,wire,budget,context}.rs` and `BUILD.bazel`; confirmed `cancel`, `error`, `config`, `types`, and `wire` form a serde_json-only closure and identified every full-framework consumer in `harness_cli_core`.
- [x] 3.2 Created `//core/framework:framework_core` with a dedicated crate root and the pure modules (`cancel`, `error`, `config`, `types`, `wire`), limited deps to serde_json; updated full `//core/framework:framework` to depend on `framework_core`, removed duplicate source files, and re-exported the same module/item paths.
- [x] 3.3 Updated `harness_cli_core` modules to use `framework_core` for cancellation, endpoint/model config validation, error/redaction types, and turn/usage/pruning metadata; moved `ContextBudget` construction to `harness_cli_session` and implemented equivalent budget validation in `harness_cli::config` with regression coverage matching existing budget invariants.
- [x] 3.4 Retargeted the eight light tests and `harness_cli_core` dependencies so they reach `framework_core` only; kept full `framework` only for `harness_cli_session`, `session_test`, `e2e_test`, and the binary; updated direct test deps as needed.
- [x] 3.5 Verified and reviewed: ran `bazel test //core/framework/... //core/harness_cli/... --nocache_test_results`; verified empty `somepath` from all eight light tests to `//core/framework:framework`, `curl_native`, and libpython; reviewed framework re-export compatibility, no behavior drift in config/budget errors, comment-free sources, ownership/modes; logged `D-10-01` under loop Phase 10.

### Phase 3 verification evidence (2026-12-22)
- `bazel test //core/framework/... //core/harness_cli/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 25 out of 25 tests: 25 tests pass.` (15 framework, 10 harness; includes new `budget_validation_messages_match_framework_invariants` regression coverage).
- `bazel query 'deps(//core/framework:framework_core)'` project nodes contain only `framework_core`, its six source files, and `//third_party/serde_json:serde_json`; `somepath` from `framework_core` to `curl_native`, libpython, `flate2`, `regex`, and `openssl` → `Empty results`.
- `bazel query 'deps(//core/framework:framework, 1)'` still shows `:framework_core`, `:curl_native`, tokenizer assets, `flate2`, `regex`, and `serde_json`; framework re-export compatibility verified by all 15 framework tests.
- `D-10-01` (Nitpick, Consistency, Closed/Fixed): trailing blank line at `core/framework/src/lib.rs` EOF fixed to single newline; `git diff --check` clean; Starlark lint passed; ownership/modes `999:992` with `0660` files and pre-existing `0770` directories.

## Phase 4: Refine test targets and split heavy end-to-end coverage [DONE]
Implementation skills to load before editing: `code-philosophy`, `testing-philosophy`, `internal-logic-philosophy`. Review skill: `code-review`.

- [x] **4.1 Load the listed skills and audit remaining test dependency closures**: ran `bazel query` across every `//core/harness_cli:*_test` target and classified eight light tests, `session_test` as session-heavy, and `e2e_test` as black-box; confirmed every remaining direct dep on a light test is used by its imports.
- [x] 4.2 Kept light test targets minimal (`cli_test`, `theme_test` -> core only; `config_test`, `render_test` -> core + `serde_json`; `stats_test`, `editor_test`, `vim_test` -> core + `framework_core`; `input_test` -> core + `framework_core` + `libc`); no test names, contracts, or assertions changed.
- [x] 4.3 Split `e2e_test` into two black-box subprocess tests depending only on `:harness_cli_core` and `serde_json` with `data = [":harness_cli"]`; moved the three in-process editor/e2e tests and fake-terminal helpers into `session_test` with every assertion preserved.
- [x] 4.4 Updated `core/harness_cli/README.md` with target layout, light/session-heavy/black-box classification, `bazel query` audit commands, and the black-box runfile data-edge note.
- [x] 4.5 Verified and reviewed: ran `bazel test //core/harness_cli/... //core/framework/... //core/tools/python_eval/... --nocache_test_results`; recorded final light-test query results proving no libpython/curl/OpenSSL reachability and retained heavy targets; reviewed behavior preservation, comment-free sources, ownership/modes; recorded no defects under loop Phase 11 (`D-11-NN` scope).

### Phase 4 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... //core/framework/... //core/tools/python_eval/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 34 out of 34 tests: 34 tests pass.` (15 framework, 10 harness, 9 python_eval).
- `bazel query 'deps(//core/harness_cli:e2e_test, 1)'` project nodes → `e2e_test`, `tests/e2e_test.rs`, `harness_cli_core`, `harness_cli` (data runfile), and `serde_json`; `e2e_test` contains 2 tests and `session_test` 19 tests.
- For all eight light tests, `somepath` to `//core/framework:framework`, `//core/framework:curl_native`, `//third_party/cpython:libpython`, `//core/tools/python_eval:python_eval`, `//core/tools/python_eval:cpython_native`, `//core/harness_cli:harness_cli_lib`, and `//third_party/openssl:openssl` → `Empty results`; heavy `session_test` and `harness_cli` retain non-empty paths.
- `bazel test //tools/lint/starlark:no_comments --nocache_test_results --jobs=2` → `Executed 1 out of 1 test: 1 test passes.`; comments/hygiene/ownership/modes audited clean; README synchronized.

## Phase 5: Final verification, review, and completion [DONE]
Implementation skills to load before editing: `testing-philosophy`, `code-philosophy`, `code-review`. Review skill: `code-review`.

- [x] **5.1 Load the listed skills and run focused confirmation**: ran the complete `//core/harness_cli/...`, `//core/framework/...`, and `//core/tools/python_eval/...` test sets with `--nocache_test_results` and captured dependency-query evidence for all light and heavy targets.
- [x] 5.2 Ran repository verification per project policy: `bazel build //...`, `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results`, and `bazel run //tools:verify`; recorded the four documented missing-`bwrap` host-prerequisite failures rather than masking them.
- [x] 5.3 Audited repository hygiene and contracts: no comments added in Rust/Starlark/C files, no `WORKSPACE`, new files/directories owned `999:992` with `0660`/`0770` modes, no unrelated edits, plan/docs synced, public import paths preserved or documented.
- [x] 5.4 Reviewed the complete diff with `code-review`: confirmed each phase removed the intended dependency edges, no behavior/contract regression, no speculative abstraction beyond the target split; logged and closed `D-12-01` (stale docs plan/defect log); marked the plan complete.

### Phase 5 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... //core/framework/... //core/tools/python_eval/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 34 out of 34 tests: 34 tests pass.` (15 framework, 10 harness, 9 python_eval).
- Final query evidence for all eight light tests (`cli_test`, `config_test`, `theme_test`, `render_test`, `stats_test`, `input_test`, `editor_test`, `vim_test`): `somepath` to `//third_party/cpython:libpython`, `//core/tools/python_eval:cpython_native`, `//core/framework:curl_native`, `//third_party/openssl:openssl`, `//core/framework:framework`, `//core/tools/python_eval:python_eval`, and `//core/harness_cli:harness_cli_lib` → `Empty results`.
- Heavy targets remain covered and green: `session_test` and `harness_cli` have non-empty `somepath` to full `framework`, `curl_native`, `openssl`, `cpython_native`, and `libpython`; `e2e_test` has only its documented `:harness_cli` data/runfile edge to those heavy nodes (2 black-box subprocess tests), and its compile/link deps are `:harness_cli_core` + `serde_json`.
- `bazel build //...` → `Found 279 targets... Build completed successfully, 68 total actions` (only pre-existing `editor_test` unused-variable warning).
- `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results` → `Executed 93 out of 93 tests: 89 tests pass and 4 fail locally`; the four failures are the documented missing-`bwrap` host-prerequisite tests (`//core:opencode_image_test`, `//core:opencode_mount_test`, `//core:playwright_image_test`, `//third_party/brave-search-mcp:runtime_test`).
- `bazel run //tools:verify` → build step `Build completed successfully`; test step `Executed 4 out of 91 tests: 87 tests pass and 4 fail locally` with the same four missing-`bwrap` failures and `verify: bazel test failed: exit status 3`.
- Hygiene/contracts: Rust/Starlark scan found no added comments; `git diff --check` clean; no `WORKSPACE`/`WORKSPACE.bazel`; files `999:992`/`0660`, directories `999:992`/`0770`; public framework/umbrella Python/Rust import paths preserved via re-exports; no commits/tags/pushes/publishes/deploys/service restarts; unrelated pre-existing work preserved.
- Defect log: `D-12-01` (Minor, Consistency, Closed/Fixed) recorded in `.ralph/20261222T031542Z-harness-cli/defects.md` and mirrored in the docs defect log; no open Critical/Major defects.

## Notes
- 2026-12-22: Plan created from the `core/harness_cli` test dependency audit; implementation has not started.
- 2026-12-22: Expected steady-state classification: eight light tests (`cli`, `config`, `theme`, `render`, `stats`, `input`, `editor`, `vim`) link only pure Rust/core targets; `session_test`, in-process session/e2e coverage, and the `harness_cli` binary remain full framework + python_eval links.
- 2026-12-22: Every phase prompt must load its listed design/coding philosophy skills and include implementation, verification, review, and defect classification/logging.
- 2026-12-22: Appended to the Harness CLI Ralph loop as stages `08`–`12` in `.ralph/20261222T031542Z-harness-cli/`; those stage prompts use defect IDs `D-08-NN` through `D-12-NN` in the loop's `defects.md`.
- 2026-12-22: All five dependency-slimming phases completed and verified; steady-state dependency classification confirmed by `bazel query`.
