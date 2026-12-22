---
status: complete
phase: 7
updated: 2026-12-22
---

# Implementation Plan — Harness CLI (`core/harness_cli`)

## Goal
Deliver a standalone `harness-cli` executable that connects `//core/framework:framework` to an OpenAI-compatible `/chat/completions` endpoint with exactly two registered tools (`python_eval` and `build_info`), an XDG JSON config with bootstrap, StreamServer-style themed streaming/stats output, and a multiline modal editor (Shift+Enter newline, Vim Normal/Visual/search).

Each phase is scoped to one context window and ends with implementation verification, review, defect classification, and defect-log update. An open Critical or Major defect blocks the next phase. Do not commit, tag, push, publish, deploy, or restart live services unless the user explicitly asks.

## Context & Decisions
| Decision | Rationale | Source |
|----------|-----------|--------|
| New crate `core/harness_cli`, binary target `//core/harness_cli:harness_cli`, standalone, depending on `//core/framework:framework` and `//core/tools/python_eval:python_eval` | Keeps the binary inside `core/` so `bazel build //...` and `//core/...` tests cover it; no deploy/container integration in this work | Design grilling Q1/Q9 |
| Config path `XDG_CONFIG_HOME/harness/config.json` falling back to `HOME/.config/harness/config.json`, plus `--config <path>` override | Mirrors `/root/dev/strimserver/core/cli` conventions and supports deterministic tests | Design grilling Q1; `/root/dev/strimserver/core/cli/src/config.rs` |
| JSON config is camelCase with `deny_unknown_fields`; `baseUrl` required; `apiToken` optional default `""`; defaults: `model` `minicpm5-2b`, `baseUrl` `http://llama.cpp:3000/v1`, `systemPrompt` `""`, `contextWindowTokens` 131072, `reservedOutputTokens` 8192, `safetyMarginTokens` 64, `maxToolOutputBytes` 16384, `maxToolRounds` 16, `pythonTimeoutSeconds` 5, `pythonOutputCapBytes` 16384 | Explicit validated contract; MiniCPM default enables pinned exact prompt accounting; all budget/python settings live in the config file | Design grilling Q3/Q4/Q7/Q34/Q45 |
| Theme fields/defaults copied from StreamServer: `textColor` `#ffffff`, `thinkingTextColor` `#b0b0b0`, `toolCallColor` `#ffffff`, `agentResponseColor` `#ffffff`; xterm-256 quantization; ANSI only on TTY; TTY color capability check fails startup like StreamServer | Preserves StreamServer look/theme semantics | Design grilling Q2/Q29 |
| Missing config bootstraps interactively on stderr: `apiToken (optional): ` (secret/no-echo on TTY, empty allowed), `baseUrl: `, validates, atomically writes full config with `0600` permissions | Matches StreamServer bootstrap while supporting endpoints that need no auth | Design grilling Q2/Q9/Q30/Q34 |
| Framework change: empty `api_token` is valid; `wire::build_headers` omits `Authorization` when token is empty; non-empty token behavior unchanged | `EndpointConfig` currently rejects empty tokens and always emits a Bearer header, conflicting with no-auth endpoints | Design grilling Q30/Q34 |
| Only `--help`, `--version` (`harness-cli <version> (<commit>)`), and `--config <path>`; unknown args exit 2 | Config-file-driven behavior like StreamServer; version from build provenance | Design grilling Q7/Q21/Q29 |
| Extend shared `//tools/build_info` writer and `//rules:build_info.bzl` with a `rust` mode generating `BUILD_INFO_RS` (`VERSION`, `COMMIT`) while preserving existing deploy manifest output | Needed by `--version` and the model-visible `build_info` tool; mirrors StreamServer build-info generation | Design grilling Q7/Q21/Q29 |
| Registered tools are exactly `python_eval` and `build_info`; `build_info` has empty object parameters, returns `{"version","commit"}`, `parallel_safe` false | Two-tool model surface settled in grilling | Design grilling Q21/Q29 |
| Trivial AllowAll `ToolPolicy`; `python_eval` config uses `pythonTimeoutSeconds` and `pythonOutputCapBytes` | Single trusted local harness; framework requires explicit policy | Design grilling Q5/Q19 |
| Model default `minicpm5-2b`; default base URL `http://llama.cpp:3000/v1`; no template/model options beyond framework defaults | Uses pinned MiniCPM tokenizer/template for exact accounting | Design grilling Q4/Q21/Q34 |
| No startup network preflight | Framework targets generic OpenAI-compatible endpoints without StreamServer health/usage/model endpoints | Design grilling Q7/Q29 |
| Renderer writes prompt, thinking, assistant response, tool calls/results, and stats to stdout using StreamServer-style sections/theme; bootstrap prompts, startup failures, turn errors, search not-found notices go to stderr | StreamServer fidelity supersedes earlier stdout/stderr split | Design grilling Q3/Q29 |
| REPL reproduces StreamServer per-assistant-step and per-tool-step stats blocks plus session summary using framework `TurnMetadata`/`UsageMetadata`/`TurnReport`, with cost only when present and pruning shown when nonzero | Presentation parity using framework data rather than opencode billing fields | Design grilling Q4/Q29 |
| Interactive prompt uses `[I]> `, `[N]> `, `[V]> ` in the Prompt theme color; Enter submits; Shift+Enter/Ctrl+J insert newline and enter Insert; blank/whitespace-only buffers ignored; submitted content sent verbatim with internal newlines and no trailing newline | Settled modal prompt and submission contract | Design grilling Q44/Q45/Q47/Q48 |
| Raw-mode multiline editor implemented in-repo with `libc` only (no new editor crate): RAII termios restore, UTF-8 editing, arrows/Home/End/Ctrl+A/E, Backspace/Delete, bracketed paste, width-aware redraw, kitty keyboard protocol with Shift+Enter encodings `CSI 13;2u`, `CSI 27;2;13~`, `ESC CR`, bare Esc 30 ms disambiguation | No terminal-editor crate is pinned; minimal deterministic implementation | Design grilling Q34/Q44 |
| Non-TTY stdin uses line-based reading (each line one turn); tests use injectable input/memory input | Enables deterministic CLI tests without a terminal | Design grilling Q34 |
| Vim-style modal editing: Insert/Normal/Visual; motions `h j k l w W b B e E 0 ^ $ gg G` with counts; operators `d c y` with motions and doubled `dd cc yy`; `x X D C s S r<char> J p P`, entries `i I a A o O`, `u`/`Ctrl+R` with per-command/per-insert-session snapshots; single unnamed register; Visual `v`/`V` char/linewise only, reverse-video selection, `o` swap ends, `d/c/y/x p/P r`; search `/` `?` literal case-sensitive substring wraparound, empty repeats, `n`/`N`, Esc cancel; history in-memory via Up/Down at boundaries and `Ctrl+P`/`Ctrl+N` | Settled Vim scope including Visual and search | Design grilling Q44/Q47/Q48 |
| Ctrl-C two-stage shutdown: first press cancels in-flight turn via `CancellationToken`, prints session summary, exits 0; second press force-exits 130; Ctrl-D on empty buffer gracefully shuts down, otherwise deletes under cursor; Turn errors print to stderr and keep REPL alive | StreamServer-style shutdown with framework cancellation and rollback | Design grilling Q6/Q29/Q34/Q44 |
| Offline verification only: loopback mock OpenAI SSE server, real `python_eval` and `build_info` tool rounds, memory input/key sequence tests | Deterministic, hermetic tests matching framework test style | Design grilling Q10/Q34/Q48 |
| Signal handling implemented with `libc` two-stage atomic state plus a bounded monitor thread that cancels the active `CancellationToken`; no new signal crate | Existing `libc` dependency is already pinned; bounded watcher avoids unsafe global token references | Concurrency/code philosophy; design grilling Q6/Q29 |

## Phase 1: Shared prerequisites — empty-token framework contract and Rust build info [DONE]
- [x] **1.1 Allow empty API tokens in the framework**: `EndpointConfig::validate` accepts empty `api_token` while non-empty tokens still reject whitespace/control characters; `wire::build_headers` omits `Authorization` when empty and keeps `Bearer <token>` when non-empty; `Debug`/error redaction unchanged; added/updated `config_test`, `wire_test`, and `transport_test` coverage; updated `core/framework/README.md`.
- [x] 1.2 Extend `tools/build_info/build_info_writer.go` and `rules/build_info.bzl` with a `rust` mode that generates a Rust source file defining `VERSION` and `COMMIT` from Bazel stable status, mirroring `/root/dev/strimserver/tools/build_info` while preserving the existing `BUILD-INFO.txt` deploy manifest behavior and call signature compatibility; added `build_info_writer_test.go` and `//:harness_cli_build_info_rs` verification target.
- [x] 1.3 Verify and review: run focused framework tests, build-info writer tests, and focused Bazel builds; inspect diff for contract compatibility, no comments, ownership/modes; log defects.
- [x] 1.4 Record Phase 1 evidence in this plan and `defects.md`; phase gate passed and moved to phase 2.

### Phase 1 verification evidence (2026-12-22)
- `bazel test //core/framework:config_test //core/framework:wire_test //core/framework:transport_test //core/framework:error_test //tools/build_info:build_info_writer_test //tools/lint/starlark:no_comments --nocache_test_results` → `Executed 6 out of 6 tests: 6 tests pass.`
- `bazel build //:harness_opencode_arm64_deployment_build_info //:harness_cli_build_info_rs //tools/build_info:build_info_writer` → `Build completed successfully, 15 total actions.`
- `bazel-bin/BUILD-INFO.txt` → `GIT_TAG=v0.0.0` and `GIT_COMMIT=0000000000000000000000000000000000000000` (existing manifest unchanged).
- `bazel-bin/build_info.rs` → `pub const VERSION: &str = "0.0.0";` and `pub const COMMIT: &str = "0000000000000000000000000000000000000000";` (comment-free).
- Ownership/modes verified: changed files `0660`, directories `0770`, group/owner `999:992`; `git diff --check` clean; no `WORKSPACE`; no commits/tags/pushes/deploys/service restarts; pre-existing unrelated work preserved.
- Defect log: `No defects found.` under Phase 1 in `.ralph/20261222T031542Z-harness-cli/defects.md`.

## Phase 2: CLI crate scaffold, JSON config, bootstrap, and CLI flags [DONE]
- [x] 2.1 Create `core/harness_cli/BUILD.bazel` with library `harness_cli_lib` (crate `harness_cli`) and binary `//core/harness_cli:harness_cli`, module skeleton (`lib.rs`, `main.rs`, `config.rs`, `cli.rs`), dependency wiring to framework/python_eval/serde/serde_json/libc and generated Rust build info; kept sources comment-free.
- [x] 2.2 Implemented `config.rs`: camelCase config with the agreed 15 fields/defaults, optional `apiToken` default `""`, required `baseUrl`, strict unknown-field rejection, framework endpoint/model/budget validation plus module URL-authority/port, token, model, color and nonzero-limit validators, `PythonEvalConfig` validation, XDG/HOME path resolution with injected test helper, `parse_json`, `load_from_path`, atomic `0600` `write_atomic` (parent creation, same-dir temp file, fsync, rename), debug token redaction, and TTY-only libc termios no-echo secret input helper.
- [x] 2.3 Implemented bootstrap: missing config prompts `apiToken (optional): ` then `baseUrl: ` on stderr, allows empty token, validates before writing, writes full defaulted config atomically with `0600`, returns config; non-NotFound read errors fail without prompting or writing; injectable writer/line-reader helpers added.
- [x] 2.4 Implemented CLI dispatch (`--help`, `--version`, `--config <path>`, unknown/missing/extra arg exit 2 with usage on stderr) and wired generated build info (`harness-cli <version> (<commit>)`); session startup is a clean exit-1 deferred stub for Phase 6.
- [x] 2.5 Added deterministic `config_test` and `cli_test` coverage for parsing/defaults/unknown fields/all validation failures (empty token allowed), path resolution XDG/HOME combinations, bootstrap empty/invalid/no-write/`0600`, atomic write parent creation/permissions, CLI help/version/unknown/extra/missing/flag-like path outcomes, deferred session clean failure, build-info constants, and debug token redaction.
- [x] 2.6 Verified and reviewed: focused tests/builds and binary CLI checks passed; reviewed error messages for secret leakage, validation boundaries, no comments, ownership/modes; no defects found.

### Phase 2 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... --nocache_test_results` → `Executed 2 out of 2 tests: 2 tests pass.` (`cli_test`, `config_test`; also passed with `--jobs=1` during rebuilds after a transient remote-cache `UNAVAILABLE`).
- `bazel test //tools/lint/starlark:no_comments --nocache_test_results` → `Executed 1 out of 1 test: 1 test passes.`
- `bazel build //core/harness_cli:harness_cli` → `Build completed successfully, 1 total action.`
- `bazel-bin/core/harness_cli/harness_cli --help` → usage/options printed, exit `0`.
- `bazel-bin/core/harness_cli/harness_cli --version` → `harness-cli 0.0.0 (0000000000000000000000000000000000000000)`, exit `0`.
- `bazel-bin/core/harness_cli/harness_cli --nope` → unknown-argument message and usage on stderr, exit `2`; no-argument deferred session → clean stderr message, exit `1` (no panic).
- Generated `bazel-bin/core/harness_cli/build_info.rs` contains `pub const VERSION: &str = "0.0.0";` and `pub const COMMIT: &str = "0000000000000000000000000000000000000000";` (comment-free).
- New files/directories comment-free; ownership/modes `999:992`, directories `0770`, files `0660`; no `WORKSPACE`; `git diff --check` clean; no commits/tags/pushes/deploys/service restarts; unrelated pre-existing work preserved.
- Defect log: `No defects found.` under Phase 2 in `.ralph/20261222T031542Z-harness-cli/defects.md`.

## Phase 3: Theme, renderer, and StreamServer-style stats presentation [DONE]
- [x] 3.1 Implemented `core/harness_cli/src/theme.rs`: `Color` `#RRGGBB` parsing and xterm-256 cube/grayscale quantization, 8 `StyleRole`s, `Theme::from_config`/`from_colors`, ANSI prefix/style helpers, `ColorProbe` with `TERM` heuristic and `tput colors` probe, and `stdout_is_tty`/`stdin_is_tty`; comment-free and using existing deps/libc.
- [x] 3.2 Implemented `core/harness_cli/src/render.rs`: StreamServer-style `Renderer<W>` sections/spacing, `PromptMode` prefixes (`[I]> `, `[N]> `, `[V]> `), thinking, agent response, compact tool call, indented tool result, error, stats, end-section/blank-line, immediate flush, and `reverse_video` selection helper.
- [x] 3.3 Implemented `core/harness_cli/src/stats.rs`: framework `TurnMetadata`/`UsageMetadata`/`ContextPruning` accumulation and formatting for assistant steps (cost only when `Some`), tool steps, nonzero pruning, tool aggregates, and session summary with optional cost and no opencode billing/allowance fields.
- [x] 3.4 Added deterministic tests `theme_test`, `render_test`, and `stats_test` covering color parse/quantization/bad config colors, ANSI/plain exact output, section spacing, prompt modes, tool call/result formatting, selection reverse-video, stats with/without cost, token fields, pruning, tool aggregates, and session summary.
- [x] 3.5 Verified and reviewed: focused tests/build/lint passed; reviewed parity with StreamServer, terminal capability failure behavior, no comments, ownership/modes; no defects found.

### Phase 3 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... --nocache_test_results --jobs=1` → `Executed 5 out of 5 tests: 5 tests pass.` (`cli_test`, `config_test`, `render_test`, `stats_test`, `theme_test`; the first default-jobs invocation hit a transient remote-cache `UNAVAILABLE` exit 34 and passed on retry).
- `bazel test //tools/lint/starlark:no_comments --nocache_test_results --jobs=1` → `Executed 1 out of 1 test: 1 test passes.`
- `bazel build //core/harness_cli:harness_cli --jobs=1` → `Build completed successfully, 1 total action.`
- Exact rendered byte assertions passed for ANSI/plain transcript sections, `[I]> `/`[N]> `/`[V]> ` prompts, tool call/result formatting, flush behavior, and reverse-video selection; stats assertions passed for absent/zero cost, token fallback totals, pruning nonzero/zero, tool aggregates, and session summary.
- New/changed files comment-free (grep plus Starlark lint passed); ownership/modes `999:992`, directories `0770`, files `0660`; no `WORKSPACE`; `git diff --check` clean; no commits/tags/pushes/deploys/service restarts; pre-existing unrelated work preserved.
- Defect log: `No defects found.` under Phase 3 in `.ralph/20261222T031542Z-harness-cli/defects.md`.

## Phase 4: Terminal input core and raw-mode multiline Insert editor [DONE]
- [x] 4.1 Implement injectable input abstraction (`LineInput`, `ReadOutcome`, `MemoryInput`, non-TTY `StdinInput`) using `poll` and shutdown-state checks so each non-TTY line is one submitted turn and EOF exits.
- [x] 4.2 Implement raw-mode TTY editor using only `libc`: termios raw mode with RAII restore, read/poll loop, UTF-8 text buffer, cursor movement (Left/Right/Up/Down/Home/End/Ctrl+A/Ctrl+E), Backspace/Delete, width-aware redraw using `TIOCGWINSZ` (fallback 80), and prompt/continuation layout (`> ` first line, two-space continuations) with prompt coloring support.
- [x] 4.3 Implement Shift+Enter/multiline protocol: push/enable kitty keyboard protocol on enter and pop/restore on exit, decode `CSI 13;2u`, `CSI 27;2;13~`, `ESC CR`, and Ctrl+J as newline insertion (entering Insert), plain Enter submits, bare Esc uses 30 ms timeout when kitty is unavailable, bracketed paste inserts literal multiline text without submitting, Ctrl+C/Ctrl+D hooks call the agreed session actions.
- [x] 4.4 Add deterministic key-decoder and buffer/editor tests using injected byte/key streams and fake writers/widths: UTF-8 insertion, cursor/wrap redraw, backspace/delete, paste, all Shift+Enter encodings, Enter submission, whitespace-only rejection, Esc timeout behavior, non-TTY line mode, and terminal mode restore on normal/error paths.
- [x] 4.5 Verify and review: `bazel test //core/harness_cli/... --nocache_test_results`; inspect unsafe libc scopes, termios restoration, bounds/clamping, no comments, ownership/modes, and log defects with `D-04-NN`.

### Phase 4 verification evidence (2026-12-22)
- Implemented in `core/harness_cli/src/{input,keys,editor}.rs` and covered by `input_test` and `editor_test`; Phase 4 defects and follow-up fixes were recorded under Phase 5 as `D-05-01`..`D-05-05`.
- Verified by later full harness runs including `bazel test //core/harness_cli/... --nocache_test_results` (10 tests pass in Phase 7); ownership/modes `999:992`, directories `0770`, files `0660`; no comments in touched Rust/Starlark sources; no `WORKSPACE`; no commits/tags/pushes/deploys/service restarts.

## Phase 5: Vim modal editing, Visual mode, search, history, and undo [DONE]
- [x] 5.1 Add modal state machine on the editor core with Insert/Normal/Visual modes, mode indicator updates (`[I]`, `[N]`, `[V]`), Esc transitions, and Insert-session reset after submission.
- [x] 5.2 Implement Normal commands: motions with counts (`h j k l w W b B e E 0 ^ $ gg G`), operators with motions and doubled forms (`d c y`, `dd cc yy`), `x X D C s S r<char> J p P`, mode entries (`i I a A o O`), unnamed register, and undo/redo (`u`, `Ctrl+R`) with snapshots per normal command and per insert session.
- [x] 5.3 Implement Visual mode: `v` characterwise and `V` linewise selection (no blockwise `Ctrl+V`), reverse-video rendering of selected range, `o` swap ends, motions with counts, `d/c/y/x`, `p/P` replacement, `r<char>`, undo/redo, and Esc/v/V exit.
- [x] 5.4 Implement search and history: `/` forward and `?` backward prompt with literal case-sensitive substring matching, wraparound, Enter confirm, empty-repeat last pattern, `n`/`N`, Esc cancel, Ctrl+C global shutdown, not-found notice to stderr; in-memory submission history via Up/Down at buffer boundaries and `Ctrl+P`/`Ctrl+N`; normal `j`/`k` stay line motions.
- [x] 5.5 Add deterministic tests for Normal/operator/count/register/undo sequences, Visual char/line selection operations and rendering, search forward/backward/wrap/repeat/cancel/not-found, history navigation in Insert/Normal, Ctrl+D behaviors, and mode indicator transitions.
- [x] 5.6 Verify and review: `bazel test //core/harness_cli/... --nocache_test_results`; review modal state/pure update logic, UTF-8 boundary safety, selection/cursor invariants, no comments, ownership/modes, and log defects with `D-05-NN`.

### Phase 5 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... --nocache_test_results --jobs=2` → `Executed 8 out of 8 tests: 8 tests pass.` (`cli_test`, `config_test`, `editor_test`, `input_test`, `render_test`, `stats_test`, `theme_test`, `vim_test`).
- `bazel test //core/harness_cli:vim_test --nocache_test_results --test_output=errors` → `Executed 1 out of 1 test: 1 test passes.`
- Implemented modal state machine in `editor.rs` with typed `ModeState`/`Pending`/`Register`/`Snapshot` state; Normal motions/operators/counts/doubled forms/entries, unnamed register, per-command and per-insert-session undo/redo, Visual char/line selection with reverse-video `Frame` rendering and `o`/`d`/`c`/`y`/`x`/`p`/`P`/`r`, literal case-sensitive wraparound search with `/`/`?` prompts, `n`/`N`, Esc cancel, stderr not-found notices, history navigation via boundary Up/Down and `Ctrl+P`/`Ctrl+N`, and `Ctrl+C`/`Ctrl+D` actions.
- Added `tests/vim_test.rs` covering Normal motions/counts/operators/register/undo/redo, multiline linewise `dd`/`cc`/`yy`, Visual char/line selection/replacement/reverse-video rendering, search forward/backward/wrap/repeat/cancel/not-found/stderr notice, history in Insert/Normal and across prompts, UTF-8/empty-buffer/count safety, decoder Ctrl keys/blockwise rejection, `Ctrl+C`/`Ctrl+D`, and prompt indicator transitions.
- Updated pre-existing Phase 4 test/input defects found during verification (logged as `D-05-01`..`D-05-04`) and fixed normal-cursor newline clamping (`D-05-05`).
- `git diff --check -- core/harness_cli` clean; no comments in touched Rust/Starlark sources; ownership/modes verified `999:992`, directories `0770`, files `0660`; no `WORKSPACE`; no commits/tags/pushes/deploys/service restarts; unrelated pre-existing work preserved.
- Defect log: `D-05-01`..`D-05-05` recorded and closed under Phase 5 in `.ralph/20261222T031542Z-harness-cli/defects.md`; no open defects remain.

## Phase 6: Session runtime — agent assembly, tools, observer/renderer bridge, signals, and REPL [DONE]
- [x] 6.1 Assembled `Session::new` from validated config: `EndpointConfig::new(base_url, api_token)`, `ModelOptions::new(model)` with framework defaults, `AgentConfig` system prompt, `ContextBudget` from all budget fields, `ToolRegistry` with only `PythonEvalTool::new(config.python_eval_config())` and `BuildInfoTool`, `AllowAll` policy, configured `max_tool_rounds`, fresh `CancellationToken`, and framework default tokenizer/prompt accounting; `build_info` returns JSON `{"version","commit"}` with empty object parameters and `parallel_safe` false.
- [x] 6.2 Implemented observer/renderer bridge and REPL loop: streaming text/reasoning deltas, tool call start (`[name] args`) and result rendering, per-assistant-step/per-tool-step stats, context pruning notice, session summary, blank/whitespace submission ignoring, EOF exit 0, turn errors to stderr with REPL continuation after framework rollback, cancelled-turn graceful exit, output write error handling.
- [x] 6.3 Implemented two-stage `libc` SIGINT/SIGTERM handling with global atomic state (`RUNNING` 0, `GRACEFUL` 1, `FORCE` 2), bounded 20 ms monitor thread owned/joined by the session that cancels the active `CancellationToken` and force-exits 130 with terminal restoration, plus local two-stage `Shutdown` state and signal-handler tests.
- [x] 6.4 Wired `main.rs`/`cli.rs`/`run_cli` runtime entry: config load/bootstrap, TTY color check, theme/renderer/input/editor/session construction, CLI flag dispatch, signal install, and terminal restore on all exit paths; no network request before a user turn.
- [x] 6.5 Added offline `tests/session_test.rs` using a loopback mock OpenAI SSE server and `MemoryInput`: text-only turn/streaming stats, blank/no-preflight submissions, real `python_eval` roundtrip, `build_info` roundtrip, multiple tool rounds, tool argument/python errors and rollback continuation, HTTP/protocol/context errors continuing REPL with secret redaction, pruning/session stats output, empty-token Authorization omission, in-flight cancellation, graceful/force shutdown, monitor cancellation/join, and global signal two-stage state.
- [x] 6.6 Verified and reviewed: `bazel test //core/harness_cli/... --nocache_test_results --jobs=2 --test_output=errors`; inspected monitor ownership/join, cancellation propagation into transport, history rollback, redaction, no preflight network, comment-free sources, ownership/modes; logged `D-06-NN` defects.

### Phase 6 verification evidence (2026-12-22)
- `bazel test //core/harness_cli/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 9 out of 9 tests: 9 tests pass.` (`cli_test`, `config_test`, `editor_test`, `input_test`, `render_test`, `session_test`, `stats_test`, `theme_test`, `vim_test`).
- `bazel test //core/harness_cli:session_test --nocache_test_results --jobs=2 --test_output=errors` → `Executed 1 out of 1 test: 1 test passes.` (16 session tests across turns/tools/errors/pruning/token/shutdown).
- Manual binary offline loopback multi-turn (`harness_cli --config /tmp/opencode/harness-config.json` with `printf 'compute\ninfo\n'` against local mock SSE server) → exit `0`; rendered `[python_eval]` result `{"ok":true,"result":"42"}`, `[build_info]` result `{"commit":"0000000000000000000000000000000000000000","version":"0.0.0"}`, assistant/tool step stats, and summary `turns=2 assistant_steps=4 tool_calls=2 ... tools python_eval x1 0.00s · build_info x1 0.00s`.
- Manual binary signal checks against slow loopback server: single `SIGINT` during in-flight request → exit `0` with `[stats] summary` and no stderr; two `SIGINT`s → exit `130` without summary and no stderr.
- `bazel test //tools/lint/starlark:no_comments --nocache_test_results --jobs=2` → `Executed 1 out of 1 test: 1 test passes.`
- `git diff --check -- core/harness_cli` clean; touched Rust/Starlark sources comment-free; ownership/modes verified `999:992`, directories `0770`, files `0660`; no `WORKSPACE`; no commits/tags/pushes/deploys/service restarts; pre-existing unrelated work preserved.
- Defect log: `D-06-01`..`D-06-03` recorded and closed under Phase 6 in `.ralph/20261222T031542Z-harness-cli/defects.md`; no open defects remain.

## Phase 7: End-to-end REPL tests, documentation, audit, and final verification [DONE]
- [x] 7.1 Add end-to-end integration tests exercising config file + bootstrap/path override + CLI entry + full multi-turn REPL with loopback mock endpoint, real `python_eval` and `build_info` tools, themed renderer/stats output, search/visual/multiline editor via injected input, and Ctrl-C summary/exit behavior.
- [x] 7.2 Write `core/harness_cli/README.md` documenting config path/schema/defaults/bootstrap, `--help`/`--version`/`--config`, theme colors and TTY behavior, REPL prompt/modes/multiline keys/Vim bindings/Visual/search/history, tools, signal/error semantics, and build/test commands; update framework README and build_info docs for the empty-token and Rust build-info contracts.
- [x] 7.3 Audit repository hygiene and contracts: no comments in Rust/Starlark/Go/C touched, no `WORKSPACE`, ownership/modes `999:992`/`0770`/`0660`, no unrelated edits, offline tests only, error/secret redaction, and public contract compatibility.
- [x] 7.4 Verify and review: run `bazel build //...`, `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results` (record any documented host-prerequisite failures such as missing `bwrap`), `bazel run //tools:verify`, and focused harness tests; classify/log defects with `D-07-NN`, resolve all Critical/Major, and mark the plan complete.

### Phase 7 verification evidence (2026-12-22)
- Added `core/harness_cli/tests/e2e_test.rs` and `//core/harness_cli:e2e_test` (6 tests): real binary `--help`/`--version`/invalid-argument checks; binary `--config` path override + piped-stdin config bootstrap + full multi-turn REPL with real `python_eval` and `build_info` tool rounds and empty-token Authorization omission; in-process config-file-loaded themed renderer (custom colors/ANSI) with injected editor byte streams covering multiline Shift+Enter, Vim Normal, Visual selection, search, history, and both tools; tight-budget config-file context pruning; Ctrl-C editor shutdown summary/exit 0 and forced-shutdown exit 130 without summary.
- Added `core/harness_cli/README.md` documenting config schema/defaults/path/bootstrap, CLI flags, empty-token contract, theme/TTY check, REPL input/editor/Vim/Visual/search/history, tools, stats/output streams, signal/error semantics, and build/test/run commands. Verified `core/framework/README.md` already documents empty-token validation/Authorization omission and `rules/build_info.bzl` documents Rust mode; added `tools/build_info/README.md` for manifest/Rust writer modes and Bazel rule usage.
- Fixed the piped-stdin config bootstrap over-read defect (`D-07-01`) so bootstrap and non-TTY REPL input share a file descriptor without lost trailing lines, and stabilized the pre-existing `python_eval` worker-thread shutdown test race (`D-07-02`).
- `bazel test //core/harness_cli/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 10 out of 10 tests: 10 tests pass.` (`cli_test`, `config_test`, `e2e_test`, `editor_test`, `input_test`, `render_test`, `session_test`, `stats_test`, `theme_test`, `vim_test`).
- `bazel test //core/framework/... //tools/build_info/... --nocache_test_results --jobs=2 --test_output=errors` → `Executed 16 out of 16 tests: 16 tests pass.`
- `bazel test //core/tools/python_eval:serialized_shutdown_test --nocache_test_results --jobs=2 --runs_per_test=5` → `Executed 1 out of 1 test: 1 test passes.` (5 runs all pass).
- `bazel test //tools/lint/starlark:no_comments --nocache_test_results --jobs=2 --test_output=errors` → `Executed 1 out of 1 test: 1 test passes.`
- `bazel build //... --jobs=2` → `Build completed successfully, 46 total actions` (only pre-existing `editor_test` unused-variable warning).
- `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results` → initial run exposed the flaky `//core/tools/python_eval:serialized_shutdown_test` race (fixed as `D-07-02`); final run `Executed 92 out of 92 tests: 88 tests pass and 4 fail locally`, with only the 4 documented missing-`bwrap` host-prerequisite failures (`//core:opencode_image_test`, `//core:opencode_mount_test`, `//core:playwright_image_test`, `//third_party/brave-search-mcp:runtime_test`).
- `bazel run //tools:verify` → build step succeeded; test step ran `Executed 5 out of 90 tests: 86 tests pass` with only the 4 documented missing-`bwrap` host-prerequisite failures (including `serialized_shutdown_test` passing).
- Hygiene audit: `core/harness_cli` and `tools/build_info` files `0660`, directories `0770`, owner:group `999:992`; no `WORKSPACE`; `git diff --check` clean; no comments added in Rust/Starlark/Go/C; no new third-party dependencies; tests offline loopback/injected; token redaction preserved; both plan copies synchronized and marked complete.
- Defect log: `D-07-01` and `D-07-02` recorded and closed under Phase 7 in `.ralph/20261222T031542Z-harness-cli/defects.md`; no open Critical/Major defects remain.

## Phase 8: Extract `python_eval_config` [PENDING]
- [ ] 8.1 Inspect `PythonEvalConfig` and its public surface, defaults, validation callers, and build target; load `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `testing-philosophy`, and review with `code-review`.
- [ ] 8.2 Create `core/tools/python_eval/src/config.rs` containing the pure `PythonEvalConfig` type, `SUPPORTED_VERSION`, defaults, constructor/default behavior, and config-only validation while preserving existing values and error behavior; keep sources comment-free.
- [ ] 8.3 Add `//core/tools/python_eval:config` (`crate_name = "python_eval_config"`) with no `cpython_native`/framework/FFI deps; make full `python_eval` depend on it and re-export `PythonEvalConfig`/`SUPPORTED_VERSION` so existing `python_eval::...` imports and tests remain compatible.
- [ ] 8.4 Add/verify config tests and run focused `python_eval` tests; verify `bazel query 'deps(//core/tools/python_eval:config)'` has no `cpython_native`/libpython.
- [ ] 8.5 Review and log defects with `D-08-NN` in `.ralph/20261222T031542Z-harness-cli/defects.md`; record verification/query evidence and update plan status.

## Phase 9: Split `harness_cli` core from session/app [PENDING]
- [ ] 9.1 Load `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `testing-philosophy`, and review with `code-review`; inspect `core/harness_cli` targets, module imports, public facade, and all test imports; define the core/session boundary.
- [ ] 9.2 Create `harness_cli_core` with build info plus `cli`, `config`, `editor`, `input`, `keys`, `render`, `signal`, `stats`, and `theme`; make `config.rs` import `python_eval_config` and depend on `//core/tools/python_eval:config`; make CLI parsing/help/version dispatch session-neutral via a callback or equivalent while preserving behavior.
- [ ] 9.3 Create the session crate/target containing `session.rs` depending on core + full `framework` + full `python_eval`; make the umbrella `harness_cli` crate re-export core modules/session and retain `harness_cli::{COMMIT,VERSION,USAGE,run,run_main}` paths; update the binary target.
- [ ] 9.4 Retarget `cli_test`, `config_test`, `theme_test`, `render_test`, `stats_test`, `input_test`, `editor_test`, and `vim_test` to the core/lightweight deps; keep `session_test` and `e2e_test` on the full path; update imports only as required by crate split.
- [ ] 9.5 Run `bazel test //core/harness_cli/... --nocache_test_results`; verify no `somepath(<eight light tests>, //third_party/cpython:libpython)`; review ownership/modes/comments and log `D-09-NN`.

## Phase 10: Extract `framework_core` and remove full framework from light tests [PENDING]
- [ ] 10.1 Load `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `testing-philosophy`, and review with `code-review`; audit the pure framework module closure (`cancel`, `error`, `config`, `types`, `wire`) and every harness core consumer.
- [ ] 10.2 Add `//core/framework:framework_core` with a dedicated crate root and serde_json-only deps; update full `framework` to depend on it, remove duplicate compilation, and re-export the same module/item paths to preserve `framework::...` compatibility.
- [ ] 10.3 Update `harness_cli_core` to import `framework_core` for cancellation/errors/config/metadata; move `ContextBudget` construction to session and implement equivalent budget validation in `harness_cli::config` with regression tests.
- [ ] 10.4 Retarget the eight light tests to `framework_core` only; verify no `somepath` to `//core/framework:curl_native` or libpython; keep full framework for session/e2e/binary.
- [ ] 10.5 Run `bazel test //core/framework/... //core/harness_cli/... --nocache_test_results`; review re-export/behavior compatibility, comment-free sources, ownership/modes; log `D-10-NN`.

## Phase 11: Refine test targets and split heavy end-to-end coverage [PENDING]
- [ ] 11.1 Load `code-philosophy`, `testing-philosophy`, `internal-logic-philosophy`, and review with `code-review`; query all `//core/harness_cli:*_test` closures and classify light/session-heavy/black-box targets.
- [ ] 11.2 Trim light test `deps` to the minimum required by actual imports/behavior, keeping test names and contracts stable.
- [ ] 11.3 Split `e2e_test` into true black-box subprocess coverage using only lightweight support + `data = [":harness_cli"]`, and move in-process session/e2e coverage into the heavy session suite without weakening assertions.
- [ ] 11.4 Update `core/harness_cli/README.md` and plan/architecture notes with the target layout and `bazel query` audit commands.
- [ ] 11.5 Run focused harness/framework/python_eval tests, capture final closure query evidence, review comments/ownership/modes, and log `D-11-NN`.

## Phase 12: Final dependency-slimming verification, review, and completion [PENDING]
- [ ] 12.1 Load `testing-philosophy`, `code-philosophy`, and `code-review`; run completed `//core/harness_cli/...`, `//core/framework/...`, and `//core/tools/python_eval/...` tests with query evidence for all light tests and intended heavy targets.
- [ ] 12.2 Run repository verification per policy: `bazel build //...`, `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --nocache_test_results`, and `bazel run //tools:verify`; record exact results and documented environment-blocked failures.
- [ ] 12.3 Audit comments, `WORKSPACE` absence, ownership/modes, unrelated edits, public paths, documentation synchronization, and both plan/defect records.
- [ ] 12.4 Review the complete diff, close all Critical/Major defects with `D-12-NN`, synchronize `.ralph/20261222T031542Z-harness-cli/implementation-plan.md` and `docs/plans/2026-12-22-harness-cli-test-dependency-slimming.md`, and mark completion only when clean.

## Notes
- 2026-12-22: Plan created from the settled grilling design; implementation has not started.
- 2026-12-22: New repository files/directories must use owner `999:992`, directories `0770`, files `0660`; all Starlark/Rust/Go/C source must remain comment-free.
- 2026-12-22: Do not commit, tag, push, publish, deploy, or restart live services unless explicitly requested.
- 2026-12-22: Phase prompts live in `.ralph/20261222T031542Z-harness-cli/01-*.md` through `12-*.md` and each includes implementation, verification, review, and defect classification/logging requirements with design/coding skill guidance.
- 2026-12-22: Phases 08–12 append the `docs/plans/2026-12-22-harness-cli-test-dependency-slimming.md` plan to this Ralph loop; each stage prompt lists its implementation/review skills and uses `D-08-NN` through `D-12-NN` defect IDs in the shared defects log.
