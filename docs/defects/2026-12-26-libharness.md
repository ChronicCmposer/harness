# Defect Log — libharness shared framework config and bootstrap

Format: `H<phase>-NN` entries for harness phases, with severity (`Critical`/`High`/`Medium`/`Low`/`Info`), category, status (`open`/`fixed`/`deferred`/`blocked`), evidence, description, and resolution or next step. Open `Critical` or `High` defects block the next phase. Append entries; never rewrite historical entries.

## Phase H1 — Shared framework config and bootstrap extraction — 2026-12-27

No defects found. Checked shared `config_file` API compatibility, harness_cli full 16-field schema/defaults/error messages and public test outcomes, no duplicated bootstrap behavior, token redaction in debug/errors, comment-free sources, ownership/modes (`999:992`, files `0660`), dependency-closure queries, Starlark lint, focused framework/harness config tests, and the libpython link guard.

Verification note (not a code defect): the full phase command `bazel test //core/framework/... //core/harness_cli/... --nocache_test_results --test_output=errors` was environment-blocked only for libpython-linked targets (`session_test`, `harness_cli`, `e2e_test`): the static link action exited with `clang++: error: unable to execute command: Killed` even with `--jobs=1` (available host memory about 3.2 GiB, no swap). All 24 non-blocked tests passed, including every `//core/framework/...` target (`config_file_test` etc.) and all harness_cli light tests including `config_test`; details are recorded in the synchronized hue-lights plan.

## Phase H2 — Framework C ABI agent facade and staticlib target — 2026-12-27

### H2-01
- Severity: Medium
- Category: Reliability / prompt accounting (pre-existing framework behavior exposed by the C ABI)
- Status: open
- Evidence: A loopback mock model response with a tool call whose arguments were `{not json` returned `LIBHARNESS_STATUS_RUNTIME` with `{"error":{"status":3,"code":"runtime","message":"context error: prompt accounting failed: message 1: tool call 0 arguments are not valid JSON: key must be a string at line 1 column 2"}}` on the next model request; valid-JSON argument errors (for example `{"text":5}` and `{}`) returned tool error results and let the turn continue.
- Description: The C ABI contains the malformed-argument failure as structured error JSON without panic or secret leakage, but the framework's context projection aborts the turn on the following model request instead of feeding the malformed-argument tool error back to the model. This contradicts the README statement that malformed arguments become tool error results rather than aborting the turn.
- Resolution or next step: Keep the C ABI's structured runtime error boundary and harden the framework prompt accounting for invalid model tool-call arguments in a follow-up change with regression tests for both prompt renderers. Not introduced by Phase H2; valid-JSON argument errors are covered by `//core/framework:c_api_test`.

### H2-02
- Severity: Low
- Category: Secret handling
- Status: fixed
- Evidence: `//core/framework:c_api_test` `secret_values_are_redacted_from_error_json` passes a tool definition whose unknown field key is the configured `apiToken` and asserts the structured error JSON does not contain the token; `create_agent` redacts tool-definition parse and registration errors with `config.api_token`.
- Description: During implementation review, tool-definition validation errors were not passed through the configured-token redaction path used for config, agent-build, and runtime errors.
- Resolution or next step: Fixed in `core/framework/src/c_api.rs` by wrapping `parse_tools` errors with `redact_secret`; regression coverage added in `core/framework/tests/c_api_test.rs`.

## Phase H3 — Config/bootstrap, build-info, and initial-context C exports — 2026-12-27

No defects found. Checked contract/ABI stability, structured error secrecy/token redaction, no file writes on invalid or non-TTY missing-config paths, initial-context message ordering/pruning/accounting and creation-time overflow errors, build-info unstamped defaults and stamp propagation, exported staticlib symbols, comment-free sources, ownership/modes (`999:992`, files `0660`), `git diff --check`, framework tests, lints, and libpython link guard.

## Phase H4 — `libharness` release archive and publish wiring — 2026-12-27

No defects found. Checked archive exact layout/required files/content/modes and hermetic `pkg_tar` action with no host tools, stamped build-info propagation (`v1.2.3`/commit status then unstamped restore), `//:publish` target manifest and release tooling target list, archive/plugin/docs synchronization, comment-free sources, ownership/modes (`999:992`, files `0660`, directories `0770`), `git diff --check`, focused archive/plugin/framework tests, lints, and libpython link guard.

## Phase H5 — Harness release and `libharness` asset publication — 2026-12-27

### H5-01
- Severity: High
- Category: Release / approval gate
- Status: blocked
- Evidence: `bazel build //...` and `bazel build //... --jobs=1` failed only on libpython-linked static links with `clang++: error: unable to execute command: Killed` (`//core/harness_cli:harness_cli`, `//core/harness_cli:session_test`; about 5.0 GiB available memory, no swap). `bazel test //third_party/... //core/... //tools/... --nocache_test_results --test_output=errors` aborted on the same link kill for `//core/tools/python_eval:python_eval_suite_test`; with `--keep_going`, 116 of 118 tests passed and only `//core/harness_cli:e2e_test` and `//core/harness_cli:session_test` failed to build. `bazel run //tools:verify` passed the libpython link guard (`5 allowed target(s)`) and failed in `bazel build //...` on `//core/harness_cli:harness_cli` with the same OOM kill. Focused framework/archive/release-plugin tests passed 20/20; comment lints passed 2/2. No explicit user approval for release actions was available.
- Description: Phase H5 release actions (commit of release changes, annotated patch version bump, `--config=release` build, tag, push, canonical `//:publish`, and GitHub release upload) require explicit user approval and could not run; therefore no `libharness-linux-aarch64-musl-vX.Y.Z.tar.gz` URL or SHA-256 exists. The libpython link kills match the known host memory limit recorded in Phase H1 and are not a code defect.
- Resolution or next step: Obtain explicit user approval, then run the harness release workflow and upload the libharness archive to the matching GitHub release; record its version, URL, and SHA-256 in the plan and hue-lights status. Later phases remain blocked until then.

### H5-02
- Severity: Info
- Category: Release / approval gate closure
- Status: fixed
- Evidence: Explicit user approval granted on 2026-12-27. Pushed `main` commit `c1cfc616b2eeff917bc684946716fd0b74f6cdf3` to both `origin` and `github`. `bazel run //:bump_version -- patch` created and pushed annotated tag `v0.3.26` at `c1cfc61`. `bazel build --config=release --jobs=1 //:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment //:libharness_linux_aarch64_musl` succeeded; `bazel run --config=release --jobs=1 //:publish` succeeded. Created GitHub release `https://github.com/ChronicCmposer/harness/releases/tag/v0.3.26` and uploaded `libharness-linux-aarch64-musl-v0.3.26.tar.gz` at `https://github.com/ChronicCmposer/harness/releases/download/v0.3.26/libharness-linux-aarch64-musl-v0.3.26.tar.gz` (18,338,198 bytes); downloaded asset SHA-256 `875582746c2a6dd022fbd309db016dd6ce83d901587d7f6c3f231dec0329e814` matches the GitHub digest and the staged archive. Archive contents: `BUILD-INFO.txt` (`GIT_TAG=v0.3.26`, `GIT_COMMIT=c1cfc616b2eeff917bc684946716fd0b74f6cdf3`), `README.md`, `include/libharness.h`, `lib/libharness.a`.
- Description: Resolves the H5-01 release approval gate; no code change or new defect found during release execution.
- Resolution or next step: Release complete; `H5-01` remains as historical blocked evidence and this entry supersedes its blocked status. Hue-lights Phase L6 can pin the release asset using the recorded URL and SHA-256.

### H2-03
- Severity: Medium
- Category: Reliability / prompt accounting
- Status: fixed
- Evidence: `ConversationHistory::append_assistant` in `core/framework/src/history.rs` now stores model tool calls with whitespace-only, invalid-JSON, or non-object arguments normalized to `{}` while preserving valid object JSON and empty arguments. `//core/framework:context_test` `malformed_model_tool_arguments_are_normalized_for_both_prompt_renderers` projects normalized history through exact DeepSeek and MiniCPM prompt counters. `//core/framework:agent_test` `malformed_tool_arguments_become_error_results_for_both_prompt_renderers` runs malformed model tool calls through both `deepseek-v4.1-flash` and `minicpm5-2b` agents and asserts the turn continues, the tool callback is not invoked, and the wire request uses `{}`. `//core/framework:c_api_test` `tool_argument_errors_continue_turn_and_report_error_results` now includes `{not json` and asserts a successful structured turn, three tool error results, and normalized follow-up request arguments. `bazel test //core/framework/... --jobs=1 --nocache_test_results --test_output=errors` passed 17 of 17 tests. The updated `//core/harness_cli:session_test` regression compiled but its libpython static link remained environment-blocked with `clang++: error: unable to execute command: Killed` even with `--jobs=1`.
- Description: Closes the open Medium `H2-01` prompt-accounting failure exposed through the C ABI when a model returns malformed tool-call arguments. Execution still receives the original raw arguments and returns a tool error result; history normalization prevents the next model request from failing prompt projection.
- Resolution or next step: Fixed in `core/framework/src/history.rs` with regression coverage in `core/framework/tests/context_test.rs`, `core/framework/tests/agent_test.rs`, `core/framework/tests/c_api_test.rs`, and the updated harness CLI regression in `core/harness_cli/tests/session_test.rs`; documented in `core/framework/README.md`. `H2-01` remains as historical evidence and is superseded by this entry.

### H5-03
- Severity: Medium
- Category: Packaging / debug symbols
- Status: fixed
- Evidence: Before this change the staged `//core/framework:libharness` archive was `62,375,702` bytes with `4,665,521` bytes of `.debug_*` sections and a `4,695,120`-byte `.symtab`. The new `//core/framework:libharness_stripped` target runs the pinned `llvm-strip --strip-unneeded` action and produced a `52,540,910`-byte archive with zero `.debug_*` bytes while retaining the exported `libharness_*` symbols and archive members; `bazel build --jobs=1 //core/framework:libharness_stripped //:libharness_linux_aarch64_musl` succeeded. `bazel test //tools/lint/starlark:no_comments //tools/lint:no_sh //core/framework/... //tools/libharness_archive:archive_test --nocache_test_results --test_output=errors --jobs=1` passed 20/20, including the new per-member ELF debug-section check. `--strip-all` was rejected because it removes linker-required symbols from a static archive; `--strip-unneeded` preserves linkable symbols while removing debug and unneeded symbols. The already-uploaded v0.3.26 GitHub asset predates this change and remains unstripped; replacing it requires explicit release approval.
- Description: User requested that the `libharness` artifact and the future hue harness binary be stripped like `harness_cli`. The static release archive was packaged directly from the unstripped Rust static library, and the hue-lights plan did not require stripped hue-harness output.
- Resolution or next step: Added `//rules:strip_archive.bzl`, exposed `//third_party/llvm-strip:strip_file`, wired `//core/framework:libharness_stripped` into `//:libharness_linux_aarch64_musl`, updated the archive test and READMEs, and added hue-lights plan/stage requirements for `-Cstrip=symbols` on the hue harness binary plus final stripped-artifact audit. A republished stripped libharness asset remains approval-gated.

### H5-04
- Severity: Info
- Category: Release / stripped artifact republish
- Status: fixed
- Evidence: Explicit user approval granted on 2026-12-27 to republish the `libharness` archive to GitHub and update the downstream pin. Harness `main` at `8547bfb9555087e7b882f34927db9891c99e2506` was pushed to `origin` and `github`; `bazel run //:bump_version -- patch` tagged and pushed annotated tag `v0.3.27`. `bazel build --config=release --jobs=1 //:harness_opencode_arm64_deployment //:harness_deepseek_arm64_deployment //:libharness_linux_aarch64_musl` and `bazel run --config=release --jobs=1 //:publish` succeeded, publishing three archives under `/root/Downloads`. Created GitHub release `https://github.com/ChronicCmposer/harness/releases/tag/v0.3.27` and uploaded `libharness-linux-aarch64-musl-v0.3.27.tar.gz` at `https://github.com/ChronicCmposer/harness/releases/download/v0.3.27/libharness-linux-aarch64-musl-v0.3.27.tar.gz` (16,504,578 bytes); GitHub digest and local SHA-256 both `e198522fc3bf3d92555fd0da3b9c10f4f5d313479af08d0a1c54bcafaaa9f4f8`. Inspected archive: `BUILD-INFO.txt` has `GIT_TAG=v0.3.27` and `GIT_COMMIT=8547bfb9555087e7b882f34927db9891c99e2506`; `lib/libharness.a` is 52,540,910 bytes with 1,875 members, 0 `.debug_*` bytes, and retained `libharness_agent_new`, `libharness_config_load`, and `libharness_build_info` symbols. Hue-lights plan Notes and Phase L6 now name `v0.3.27` as the downstream pin source; `v0.3.26` remains superseded and unstripped.
- Description: Resolves the H5-03 limitation where the already-published `v0.3.26` asset remained unstripped; creates a new immutable release instead of rewriting the existing tag or asset.
- Resolution or next step: Release and upload complete; downstream pin source updated to `v0.3.27` for Phase L6 implementation. No open Critical or High defect.

### H2-04
- Severity: Medium
- Category: Reliability / prompt accounting
- Status: fixed
- Evidence: `hue-harness` reported `turn failed: context error: prompt accounting failed: message 8: tool call 0 parameter "state" must be a scalar value`. The MiniCPM renderer rejected array and object tool-call parameters, while valid Hue mutation calls carry nested object state such as `{"id":"light-1","state":{"on":{"on":true}}}`. `//core/framework:minicpm_prompt_test` now renders scalar, array, and object parameter fixtures exactly (including the former `non_scalar_param_value` error case moved to a success case and a nested `hue_set_light` state case); `//core/framework:agent_test` `nested_object_tool_arguments_are_preserved_for_both_prompt_renderers` passes both DeepSeek and MiniCPM turns; `bazel test //core/framework/... //tools/lint/starlark:no_comments //tools/lint:no_sh --jobs=1 --nocache_test_results --test_output=errors` passed 19 of 19.
- Description: The MiniCPM prompt renderer treated array and object tool-call parameters as unsupported messages, so valid nested-object Hue tool calls failed prompt accounting and aborted the turn before the next model request.
- Resolution or next step: Fixed in `core/framework/src/prompt/minicpm.rs` by rendering array and object parameter values as Python `tojson` JSON text and wrapping values containing `<`, `&`, or newlines in CDATA; fixtures, `core/framework/tests/agent_test.rs`, and `core/framework/README.md` were updated. Shipping the fix to the prebuilt Hue-lights pin requires a new approved `libharness` release.

## Post-completion session identity fix — 2026-12-27

### H2-05
- Severity: High
- Category: Protocol / session routing and host parity
- Status: fixed
- Evidence: Live `hue-harness` reported `HTTP 400 (bad-request)` with `MissingSessionID`: requests lacked the `x-opencode-session` header because session-ID generation and header attachment lived only in `core/harness_cli/src/session.rs`, so hosts entering through the framework or C ABI never sent one. The framework now generates a random `ses_<32 hex>` ID in `core/framework/src/wire.rs::new_session_id`, exports it from `framework`/`framework_core`, and `AgentBuilder::build` resolves the generated or `with_session_header`-overridden header before validation and sends it on every model request. `core/harness_cli` no longer generates or attaches the session header. New coverage in `//core/framework:agent_test` and `//core/framework:c_api_test` asserts the default generated `x-opencode-session` header and override behavior; `bazel test //core/framework/... //tools/lint/starlark:no_comments //tools/lint:no_sh --jobs=1 --nocache_test_results --test_output=errors` passed 19/19 and `bazel build //core/harness_cli:harness_cli_core --jobs=1` succeeded.
- Description: Hosts that use libharness without harness_cli sent model requests without `x-opencode-session`, so OpenCode Go/Console rejected them with `MissingSessionID` and could not route or cache the conversation. The framework owns session identity for every host.
- Resolution or next step: Fixed in `core/framework/src/wire.rs`, `core/framework/src/agent.rs`, `core/framework/src/core_lib.rs`, `core/framework/src/lib.rs`, `core/harness_cli/src/session.rs`, tests, and both READMEs; regression tests cover generated and overridden session headers through the native and C ABI paths.

## Phase S1 — Shared common config color fields — 2026-12-27

No defects found. Checked shared color schema compatibility (old configs without colors use defaults, custom colors roundtrip, unknown fields still rejected), default/validation parity (`#ffffff`, `#b0b0b0`, `#ffffff`, `#ffffff`; case-insensitive `#RRGGBB` with field-specific errors that do not echo values), common-config parse/serialize/Debug/bootstrap writes, `harness_cli` public `Config` fields/defaults/serialization/extension allowlist, secret handling (Debug token redaction preserved), comment-free sources, ownership/modes (`999:992`, files `0660`), `git diff --check`, `bazel test //core/framework:config_file_test //core/framework:config_test //core/harness_cli:config_test //tools/lint/starlark:no_comments //tools/lint/c:no_comments --jobs=1 --nocache_test_results --test_output=errors` (5/5 pass), `bazel test //core/framework:c_api_test //core/harness_cli:theme_test --jobs=1 --nocache_test_results --test_output=errors` (2/2 pass), and `bazel build //core/framework:framework_core //core/harness_cli:harness_cli_core --jobs=1` (success).

## Phase S2 — Framework session library: theme, renderer, and stats — 2026-12-27

No defects found. Checked behavior parity of ANSI/plain section rendering, tool-call/result formatting, stats formatting, common `CommonConfig`/`ColorSettings` color mapping and field-specific errors, dependency direction (`//core/framework:framework_session` depends only on `framework_core`, `libc`, and `serde_json`; no path to `harness_cli` or `third_party/cpython:libpython`), moved source/test deletion from `harness_cli`, direct `framework_session` imports in framework and `harness_cli` tests, comment-free sources, ownership/modes (`999:992`, files `0660`), `git diff --check`, `bazel test //core/framework:theme_test //core/framework:render_test //core/framework:stats_test //core/framework:config_test //core/harness_cli:config_test //core/harness_cli:cli_test --jobs=1 --nocache_test_results --test_output=errors` (6/6 pass), `bazel build //core/harness_cli:harness_cli_core --jobs=1` (success), and additional checks `bazel test //core/harness_cli:editor_test //core/harness_cli:vim_test //core/harness_cli:input_test //core/framework:c_api_test //core/framework:config_file_test //tools/lint/starlark:no_comments //tools/lint/c:no_comments --jobs=1 --nocache_test_results --test_output=errors` (7/7 pass) plus `bazel test //core/harness_cli:session_test --jobs=1 --nocache_test_results --test_output=errors` (1/1 pass).


## Phase S3 — Shared input and key decoding — 2026-12-27

No defects found. Checked line decoding and CRLF handling, TTY/secret reading with termios echo restore, non-TTY polling with the 100 ms poll timeout and shutdown/error paths, key decoding for CSI/CSI-u/modifyOtherKeys/UTF-8/bracketed paste and malformed-sequence recovery, `ESC_TIMEOUT`/`PASTE_TIMEOUT` behavior, bounded CSI/UTF-8/paste buffers (`MAX_CSI_LEN`, `MAX_PASTE_BYTES`), shared exports (`framework_session::input`/`keys` and the `harness_cli` umbrella re-export), dependency direction (`//core/framework:framework_session` has no path to `harness_cli` or `third_party/cpython:libpython`), moved source/test deletion from `harness_cli`, moved decoder tests in `//core/framework:keys_test`, comment-free sources, ownership/modes (`999:992`, files `0660`), `git diff --check`, `bazel test //core/framework:input_test //core/framework:framework_session //core/framework:theme_test //core/harness_cli:editor_test //core/harness_cli:vim_test //tools/lint/starlark:no_comments //tools/lint/c:no_comments --jobs=1 --nocache_test_results --test_output=errors` (6/6 tests pass, `framework_session` built as 1 target), `bazel build //core/framework:framework_session //core/harness_cli:harness_cli_core --jobs=1` (success), and additional checks `bazel test //core/framework:keys_test //core/harness_cli:cli_test //core/harness_cli:config_test --jobs=1 --nocache_test_results --test_output=errors` (3/3 pass) plus `bazel test //core/harness_cli:session_test --jobs=1 --nocache_test_results --test_output=errors` (1/1 pass).
