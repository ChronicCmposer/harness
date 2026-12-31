---
status: complete
phase: 14
updated: 2026-12-31
---

# Implementation Plan — libmcp, libmcp-opencode, and Hue Lights migration

## Goal

Publish a standalone, reusable MCP server runtime as `libmcp` (a Rust C ABI
static library) and a reusable OpenCode plugin library as `libmcp-opencode`
(an ESM JavaScript bundle) from the Harness repository, then migrate the Hue
Lights MCP server and its OpenCode plugin to consume those published artifacts.

Each phase fits in one context window. Each phase owns implementation,
verification, review, defect classification/logging, and plan evidence for its
scope. Work phases run in order; an open Critical or Major defect blocks the
next phase.

## Repositories and plan locations

- Harness: `/root/dev/harness`
- Hue Lights: `/root/dev/hue-lights`
- Harness plan copies:
  - `/root/dev/harness/docs/plans/2026-12-31-libmcp.md`
  - `/root/dev/harness/.ralph/20261231T041523Z-libmcp/implementation-plan.md`
- Hue Lights plan copies:
  - `/root/dev/hue-lights/docs/plans/2026-12-31-libmcp-migration.md`
  - `/root/dev/hue-lights/.ralph/20261231T041523Z-libmcp-migration/implementation-plan.md`
- Harness defect log (Phases 1–9):
  - `/root/dev/harness/.ralph/20261231T041523Z-libmcp/defects.md`
- Hue Lights defect log (Phases 10–14):
  - `/root/dev/hue-lights/.ralph/20261231T041523Z-libmcp-migration/defects.md`

Keep all four plan copies synchronized after every phase. Defect entries are
append-only; never rewrite historical entries.

## Phase contract and repository rules

Every phase:

1. Starts by loading the listed skills and inspecting the named files and
   surrounding code before editing.
2. Implements only the phase's tasks.
3. Verifies with the exact focused and canonical commands listed for that
   phase.
4. Reviews with `code-review` (correctness, security, concurrency, contract,
   tests, style, and unintended changes).
5. Classifies findings as `D-<phase>-NN` (for example `D-03-01`) and appends
   them to the phase's defect log; if none, write `No defects found.` and what
   was checked.
6. Updates its plan checkboxes and verification evidence in all plan copies.
7. Commits, tags, pushes, publishes, deploys, or restarts live services only
   when the user explicitly asks. Phase 9 is the explicit release-approval
   checkpoint; never fake a tag or bypass release preflight.

Cross-repository rules:

- New and changed files use owner:group `999:992`, directories `0770`, files
  `0660` (including `.git` entries when touched).
- Keep all Starlark, Rust, Go, C, and header source files comment-free.
- Do not add a `WORKSPACE`.
- Do not add a new link-producing target that transitively depends on
  `//third_party/cpython:libpython` in Harness; use existing test binaries or
  update the allowlist with an explicit justification.
- Never add dependency, crate, or tool version numbers to Hue Lights README or
  documentation files; exact versions live only in `pin.json` and pinned
  configuration files.
- Do not run Cargo, rustup, host `tar`/`unzip`/`patch`/`curl`, host compilers,
  or package managers from Bazel actions. Third-party crates use per-crate
  `third_party/<crate>/` pins with `pin.json`, module extensions, commits
  overlays/patches, and no crate build script runs.
- Hermetic tests use committed fixtures and loopback mocks. Live mDNS checks
  are opt-in through the documented environment gate and excluded from the
  default verification gate.
- Do not push, tag, publish, deploy, or upload to GitHub without explicit user
  approval. Hue Lights releases are not part of this plan unless separately
  requested.

## Design decisions (settled by grilling)

| Area | Decision |
|---|---|
| Deliverables | Two separate Harness deliverables under `core/framework`: `libmcp` (Rust C ABI static library) and `libmcp-opencode` (OpenCode plugin JS bundle). Application-specific Hue code stays outside both. |
| Scope | `libmcp` is strictly the generic server-side runtime: Tokio/Hyper/rmcp Streamable HTTP server, fixed `/mcp` endpoint, `GET /health`, tool bridge, mDNS advertisement, generic MCP Events engine, lifecycle/shutdown. |
| Standalone | `libmcp` is fully standalone: no header or link dependency on `libharness` or the synchronous `framework` crates; it duplicates small generic conventions rather than sharing code. |
| Layering | Idiomatic Rust core behind a thin C ABI static-library facade; only `libmcp.a` and `include/libmcp.h` are published. |
| C ABI | Handle-based opaque `libmcp_server`: `libmcp_server_new`, `libmcp_server_start`, `libmcp_server_stop`, `libmcp_server_free`, `libmcp_server_publish_event`, `libmcp_string_free`. Statuses: OK 0, INVALID_ARGUMENT 1, CONFIG 2, RUNTIME 3, PANIC 4. Errors are structured non-secret JSON `{"error":{"status":<int>,"code":"...","message":"..."}}`; null/malformed arguments return structured errors; panics crossing the ABI are contained and reported as PANIC. |
| Options | Fixed C `libmcp_server_options` struct (no `struct_size`) with scalar/callback fields and JSON strings for collections: `bind_address` (null/empty → `127.0.0.1`), `port` (0 → ephemeral), `tools_json` (required array, `"[]"` allowed), `tool_executor` (required when tools non-empty), `events_json` (optional), `event_replay` (optional), `mdns_service_type` (null/empty disables mDNS), `mdns_instance_name`, `mdns_host_name`, `mdns_txt_json`, `user_data`, `max_concurrent_tool_calls` (0 → 1), `shutdown_timeout_ms` (0 → 5000), `max_request_body_bytes` (0 → 1 MiB). |
| Tool bridge | `tools_json` is the OpenAI-style `{"type":"function","function":{"name","description","parameters"}}` array accepted by libharness; libmcp converts it to MCP `{name, description, inputSchema}`. Executor signature: `const char *(*libmcp_tool_executor)(void *user_data, const char *tool_name, const char *arguments_json, const char *request_metadata_json, int *out_is_error)`. Return is NUL-terminated UTF-8 copied immediately; null/invalid UTF-8 becomes a tool error; `request_metadata_json` is full JSON-RPC `_meta` or `{}`. Results become one MCP text content item with `isError`, no `structuredContent`. |
| Events | Event definitions come from `events_json`: `{name, description, delivery (default ["push"]), inputSchema (required object), payloadSchema (optional)}`; duplicate names rejected. `publish_event` accepts bounded records `{eventId, name, timestamp, data, cursor}` (cursor defaults to eventId; unknown fields rejected; name must be registered). `events/stream` subscription arguments match every key/value top-level in event `data` with JSON-equal value; empty arguments match all events of that name. |
| Replay | Optional host replay callback: `int (*libmcp_event_replay_callback)(void *user_data, const char *request_json, const char **out_result_json, const char **out_error_message)`. Host owns storage, retention, dedup, ordering; libmcp owns validation, pagination, stream framing, live fanout, heartbeats, cancellation, cleanup, and checking replay status. With no callback replay is empty and only live events are served. |
| Listener and mDNS | libmcp binds from host-supplied bind address/port, discovers the actual port, advertises mDNS only after listener readiness using host-supplied service type, instance name, host name, and TXT JSON; omitting the service type disables advertisement. On stop/free it unregisters and shuts down the listener. Auth/TLS and application TXT policy stay host concerns. |
| Concurrency | Callbacks may run on libmcp worker threads, so host callback state must be thread-safe. Tool calls are bounded by `max_concurrent_tool_calls` (default 1; Hue uses 1). `stop` stops accepting work, unregisters mDNS, drains in-flight callbacks within the bounded timeout, and no callbacks run after `free` returns. |
| Health | Stateless Streamable HTTP MCP at fixed `/mcp` plus `GET /health` returning 200 `{"status":"ok"}` once startup is complete. No stdio, configurable paths, auth, or TLS. |
| Archives | `libmcp-linux-aarch64-musl-vX.Y.Z.tar.gz` contains `lib/libmcp.a`, `include/libmcp.h`, `BUILD-INFO.txt` only. `libmcp-opencode-vX.Y.Z.tar.gz` contains `libmcp-opencode.js`, `BUILD-INFO.txt` only. Neither archive contains a README. |
| Bundling | Bundle the OpenCode library with the pinned Bun binary through the existing `opencode_bundle` rule; do not add an esbuild dependency or toolchain. |
| Plugin API | `libmcp-opencode.js` is a library bundle exporting `createMcpDiscoveryPlugin(options)` and reusable discovery helpers; it has no side-effectful default plugin. Options: required `serverName`, `serviceType`, `instanceName`, `buildUrl(service)`; optional `expectedTxt` (default `{}`), `lookupTimeoutMs` (1000), `retryIntervalMs` (2000), `refreshIntervalMs` (30000). The factory retries discovery until found, registers the remote server via `ctx.mcp.transform`, re-resolves periodically, updates and calls `ctx.mcp.reload()` on URL change, and cleans up scope-owned timers/background work on plugin reload. |
| Hue migration shape | Hue `core/mcp` stays Hue-specific (CLI/env, bridge/scheduler startup, Hue tools/backend, notifier/replay host callbacks, service identity/TXT, `/health` wiring) and links published `libmcp.a` through small Rust FFI declarations. Hue plugin becomes thin Hue configuration around the shared bundle, keeping server name `hue-lights`, service type `_hue-lights-mcp._tcp.local.`, instance `Hue Lights MCP`, TXT `path=/mcp` `v=1`, loopback URL `http://127.0.0.1:<srv-port>/mcp`, automation instructions/names, and Hue event contract. |
| Combined Hue pin | One `third_party/libmcp/` pin covers both archives via `pin.json` entries `library` and `opencode`, validation, and aliases `//third_party/libmcp:libmcp` and `//third_party/libmcp:libmcp_opencode`. |
| Sequence | Harness implements and publishes first (with explicit release approval); Hue then pins that immutable release and migrates. No mutable local path dependency or temporary pre-release pin. |

## Acceptance tests mapped to phases

- ABI validation: malformed/null args return structured errors; defaults are
  applied; status codes and panic containment match the contract (`P3`).
- Lifecycle: `new` validates only, `start` binds/registers/returns port, second
  `start` fails, `stop` is idempotent, `free` stops best-effort, no callbacks
  after `free` (`P3`–`P5`).
- Tool surface: `tools/list` has exact converted definitions; `tools/call`
  returns one text item and `isError`, passes full `_meta`, honours concurrency
  limit, and runs blocking callbacks off the reactor (`P3`).
- Health: `GET /health` returns 200 `{"status":"ok"}` only once ready (`P3`).
- mDNS: registration only after listener readiness, correct service record/TXT,
  no secret fields, unregister on stop/free, opt-in live check (`P4`).
- Events: definitions validation, `publish_event` validation, stream matching,
  bounded queues/overflow termination, heartbeats, cancellation, replay status
  validation, empty replay without callback (`P5`).
- Plugin library: DNS-SD resolver parsing, retry/refresh lifecycle, factory
  registration/update/reload, scope-owned cleanup, mocked context tests (`P7`–`P8`).
- Archives: exact member sets, modes, static ABI archive/header, no README,
  checksums, publish/release plugin targets (`P6`, `P8`).
- Hue pin: both archives downloaded/verified, aliases resolve, pin checksum
  failures fail the third-party gate (`P10`).
- Hue server migration: existing `core/mcp` tests plus health/ABI lifecycle
  coverage pass; tool names/schemas/results unchanged; scheduler origin
  stamping, event frames, replay/truncation, redaction, and no-origin behavior
  preserved (`P11`–`P12`).
- Hue plugin migration: bundle consumes `libmcp-opencode`; discovery and
  cleanup behavior preserved; automation instruction/name/cleanup and event
  contract tests pass (`P13`).
- Final gates: canonical build/test/verify pass in both repositories (`P14`).

## Phase 1: Harness pin — `rmcp` protocol and schema closure [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: nothing.
Defect log: Harness `.ralph/20261231T041523Z-libmcp/defects.md` (`D-01-NN`).

- [x] 1.1 Inspect Harness `third_party/README.md`, existing crate pin layout
  (`pin.json`, module extension, static `_render_build_file`), `MODULE.bazel`
  wiring, and the Hue Lights pins as reference for `rmcp` protocol/schema
  support crates.
- [x] 1.2 Add or update Harness per-crate pins for the `rmcp` protocol/schema
  support closure (including `rmcp`, macros/schema/derive crates and required
  shared pins) with SHA-256 provenance, overlays/patches where needed, and no
  build-script execution.
- [x] 1.3 Register every new extension/repo in `MODULE.bazel`; update
  `third_party/README.md` without adding dependency/tool versions to repository
  documentation.
- [x] 1.4 Build the new crate targets and run
  `bazel test //third_party:third_party_verification --jobs=1 --nocache_test_results --test_output=errors`
  plus the relevant verifier/overlay tests.
- [x] 1.5 Review with `code-review`, log defects, and update all plan copies.

Phase prompt: implement only Phase 1, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 1 evidence (2026-12-31):

- Pins added for the `rmcp` protocol/schema support closure: `rmcp`,
  `rmcp_macros`, `pastey`, `schemars`, `schemars_derive`, `dyn_clone`,
  `ref_cast`, `ref_cast_impl`, `serde_derive_internals`, `thiserror`,
  `thiserror_impl`, `unicode_general_category`, `darling`, `darling_core`,
  `darling_macro`, `ident_case`, `strsim`, `jiff`, `jiff_core`, `indexmap`,
  `equivalent`, `unicode_normalization`, and `tinyvec`. Shared `serde` and
  `serde_core` pins now enable their `rc` feature for `rmcp`.
- Every new extension/repo is registered in `MODULE.bazel`; `third_party/README.md`
  lists the new crates and overlay/patch helpers without dependency or tool
  version numbers.
- Verification passed: `bazel build --jobs=1` for all new crate targets;
  `bazel test //third_party:third_party_verification //third_party:verifier_test //third_party:pin_overlay_test //tools/lint/starlark:no_comments //tools/lint/rust:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed all 202 tests.
- `MODULE.bazel.lock` changes are generated extension entries and updated
  digests for the changed `serde`/`serde_core` extensions.
- Review with `code-review` found no defects; the Harness defect log records
  what was checked.

## Phase 2: Harness pin — `rmcp` runtime and `mdns_sd` closure [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 1.
Defect log: Harness defects (`D-02-NN`).

- [x] 2.1 Enumerate the remaining `rmcp` runtime closure and `mdns_sd` closure,
  reusing/updating compatible shared Harness pins (`tokio`, `hyper`, `serde`,
  `tracing`, `futures`, `syn`, `indexmap`, etc.).
- [x] 2.2 Add/update per-crate pins and register their extensions/repos; keep
  every crate build-scriptless and comment-free.
- [x] 2.3 Verify `bazel build @rmcp//:rmcp @mdns_sd//:mdns_sd --jobs=1`, the
  third-party gate, and any affected existing Harness build/tests.
- [x] 2.4 Inspect `MODULE.bazel.lock` as generated state, review with
  `code-review`, log defects, and update all plan copies.

Phase prompt: implement only Phase 2, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 2 evidence (2026-12-31):

- Enumerated and pinned the remaining `rmcp` runtime closure and the
  `mdns_sd` closure. New per-crate pins: `futures`, `futures_executor`,
  `futures_io`, `futures_sink`, `futures_macro`, `rand`, `rand_core`,
  `chacha20`, `uuid`, `sse_stream`, `tokio_stream`, `tokio_util`,
  `tracing_attributes`, `mdns_sd`, `flume`, `if_addrs`, `socket_pktinfo`, and
  `spin`. Shared pins updated: `rmcp` enables the server-side runtime feature
  set and deps; `futures_channel`, `futures_core`, `futures_task`, and
  `futures_util` enable the features and deps required by the `futures` meta
  crate; `getrandom` enables `std` and `sys_rng` with `rand_core`; `tracing`
  enables `attributes` and `tracing-attributes` with `tracing_attributes`.
  Every pin remains source-only, build-scriptless, and comment-free.
- Registered every new extension/repo in `MODULE.bazel`; `third_party/README.md`
  lists the new crates and documents the changed shared-pin features without
  adding version numbers to documentation.
- Verification passed: `bazel build @rmcp//:rmcp @mdns_sd//:mdns_sd --jobs=1`;
  `bazel test //third_party:third_party_verification //third_party:verifier_test //third_party:pin_overlay_test //tools/lint/starlark:no_comments //tools/lint/rust:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed all 220 tests; affected existing builds
  `bazel build //third_party/axum:axum //third_party/reqwest:reqwest //third_party/tower:tower //third_party/magic-context-dashboard:dashboard //third_party/getrandom:getrandom //third_party/futures_channel:futures_channel //third_party/futures_core:futures_core //third_party/futures_task:futures_task //third_party/futures_util:futures_util //third_party/tracing:tracing //third_party/rmcp:rmcp //third_party/mdns_sd:mdns_sd --jobs=1`
  and `bazel test //third_party/magic-context-dashboard:dashboard_test --jobs=1 --nocache_test_results --test_output=errors`
  passed; `bazel run //tools/lint/libpython_link:check` passed with 5 allowed
  targets.
- `MODULE.bazel.lock` changes are generated extension entries and updated
  digests for the changed and new extensions only.
- Review with `code-review` found no defects; the Harness defect log records
  what was checked.

## Phase 3: `core/framework/libmcp` — Rust core, C ABI, lifecycle, health, tool bridge [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phase 2.
Defect log: Harness defects (`D-03-NN`).

- [x] 3.1 Create `core/framework/libmcp/` with Rust source, `include/libmcp.h`,
  Bazel targets, and README. Keep `libmcp` standalone with no dependency on
  `framework`/`libharness`; reuse only generic owned code and third-party crates.
- [x] 3.2 Implement the C ABI contract exactly: opaque handle, status codes,
  structured non-secret error JSON, `libmcp_string_free` (null-safe), options
  validation/defaults, panic containment, `new`/`start`/`stop`/`free`,
  `publish_event` validation stub until Phase 5, and port accessor/return.
- [x] 3.3 Implement the server runtime: Tokio multi-thread runtime, loopback
  bind/default port 0, Hyper HTTP/1 accept loop, body limit, rmcp stateless
  Streamable HTTP at `/mcp`, `GET /health`, request cancellation/body bounds,
  bounded shutdown/drain, no callbacks after free, and the tool bridge with
  OpenAI-to-MCP definition conversion plus executor callback on blocking workers
  under `max_concurrent_tool_calls`.
- [x] 3.4 Add deterministic Rust/C ABI tests using loopback clients and
  in-process fake tools: validation/defaults, malformed args, lifecycle,
  callbacks, `_meta` passthrough, result content/isError/no structuredContent,
  concurrency bound, health readiness, shutdown, and panic containment.
- [x] 3.5 Run `bazel build //core/framework/libmcp/... --jobs=1`, focused tests
  with `--nocache_test_results --test_output=errors`, comment lints, review
  with `code-review`, log defects, and update all plan copies.

Phase prompt: implement only Phase 3, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 3 evidence (2026-12-31):

- Created `core/framework/libmcp/` (`BUILD.bazel`, `README.md`,
  `include/libmcp.h`, `src/{c_api,error,events,ffi,lib,options,server,tools}.rs`,
  `tests/libmcp_test.rs`) as a standalone crate depending only on pinned
  third-party crates; no `framework` or `libharness` dependency.
- Implemented the fixed `libmcp_server_options` struct and C ABI
  (`new`/`start`/`port`/`stop`/`publish_event`/`free`/`string_free`), status
  codes and structured error JSON, option defaults and validation, panic
  containment, null-safe frees, port return/accessor, and the running-only
  `publish_event` validation stub.
- Implemented the Tokio/Hyper runtime, loopback bind with ephemeral port,
  stateless Streamable HTTP at `/mcp` via rmcp, `GET /health`, request body
  bounds, request cancellation, bounded shutdown/drain, a callback gate that
  prevents callbacks after `free`, OpenAI-to-MCP tool conversion, blocking
  executor workers under `max_concurrent_tool_calls`, full `_meta` passthrough,
  single text content results with `isError` and no `structuredContent`, and
  executor error/panic containment.
- Verification passed: `bazel build //core/framework/libmcp/... --jobs=1`;
  `bazel test //core/framework/libmcp/... --jobs=1 --nocache_test_results --test_output=errors`
  passed both test targets (`libmcp_test`, `libmcp_unit_test`);
  `bazel test //tools/lint/rust:no_comments //tools/lint/c:no_comments //tools/lint/starlark:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed all three lints; `bazel run //tools/lint/libpython_link:check --jobs=1`
  reported 5 allowed targets and no new disallowed link target;
  `bazel build //core/framework/... --jobs=1` passed; ownership/modes are
  `999:992`, directories `0770`, files `0660`; no dependency, crate, or tool
  version numbers were added to README or docs.
- Review with `code-review` found no defects; the Harness defect log records
  what was checked.


## Phase 4: `libmcp` mDNS advertisement [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phase 3.
Defect log: Harness defects (`D-04-NN`).

- [x] 4.1 Add `mdns_sd`-backed advertiser abstraction and validation of host
  supplied service type, instance name, host name, and TXT JSON; a null/empty
  service type disables advertisement.
- [x] 4.2 Register only after listener readiness and successful startup; return
  registration failures through structured runtime errors, clean partial state,
  and unregister on stop/free with bounded daemon shutdown/drop cleanup.
- [x] 4.3 Add hermetic tests with an advertiser seam plus an opt-in live test
  gated by `LIBMCP_LIVE_MDNS=1`; verify no application identity/secrets are
  hardcoded in libmcp.
- [x] 4.4 Run focused build/tests, comment lints, review with `code-review`, log
  defects, and update all plan copies.

Phase prompt: implement only Phase 4, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 4 evidence (2026-12-31):

- Added `core/framework/libmcp/src/advertisement.rs` with `ServiceRecord`,
  `Advertiser`, `Advertisement`, and the `mdns_sd`-backed `MdnsAdvertiser`; the
  advertisement uses only host-supplied service type, instance name, host name,
  bind address, actual bound port, and TXT entries, and stop/drop unregister and
  shut down the daemon with bounded waits.
- Added config-time validation for `mdns_service_type`, `mdns_instance_name`,
  `mdns_host_name`, and `mdns_txt_json` (DNS-SD service label and length rules,
  `.local.` hostname rules, non-empty instance name, ASCII/NUL/`=`/length TXT
  rules) returning `CONFIG`; a null or empty service type disables mDNS and no
  application identity or secret fields are hardcoded in libmcp.
- `server::start` uses `start_with_advertiser`; registration happens only after
  the listener is bound, ready, and serving and uses the actual bound address
  and port. Registration failures return structured `RUNTIME` errors and stop
  the listener without closing the callback gate; stop/free unregister and
  propagate unregistration failures.
- Added hermetic advertiser-seam tests for registration ordering against
  `/health`, exact record/TXT contents, stop and drop unregistration, disabled
  mDNS, registration failure cleanup, and callback-gate preservation, plus C ABI
  validation/disabled-mDNS checks and an opt-in live test gated by
  `LIBMCP_LIVE_MDNS=1`.
- Verification passed: `bazel build //core/framework/libmcp/... --jobs=1`;
  `bazel test //core/framework/libmcp/... --jobs=1 --nocache_test_results --test_output=errors`
  passed both test targets (12 C ABI tests including the gated live check);
  `bazel test //core/framework/libmcp:libmcp_test --jobs=1 --nocache_test_results --test_output=errors --test_env=LIBMCP_LIVE_MDNS=1`
  passed; `bazel test //tools/lint/rust:no_comments //tools/lint/c:no_comments //tools/lint/starlark:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed all three lints; `bazel build //core/framework/... --jobs=1` passed;
  `bazel run //tools/lint/libpython_link:check --jobs=1` reported 5 allowed
  targets; ownership/modes are `999:992`, directories `0770`, files `0660`; no
  dependency, crate, or tool version numbers were added to README or docs.
- Review with `code-review` found one fixed Low test-fixture defect (`D-04-01`);
  no open Critical or High defects remain.

## Phase 5: `libmcp` MCP Events engine, publish, and replay callback [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phase 3.
Defect log: Harness defects (`D-05-NN`).

- [x] 5.1 Implement `events_json` parsing/validation (required fields, duplicate
  rejection, delivery default/validation, bounded strings) and `publish_event`
  record validation (`eventId`, `name`, `timestamp`, `data`, `cursor`; unknown
  fields rejected; registered-name requirement).
- [x] 5.2 Implement MCP Events extension capability and custom JSON-RPC
  handling for `events/list` and `events/stream`: pagination shape, subscription
  filtering/matching, bounded per-subscription buffers with overflow
  termination, heartbeats, cancellation, cleanup, and typed request keys.
- [x] 5.3 Implement the optional replay callback contract, validation of
  returned ordered events/status (`truncated`, active cursor, `hasMore`), and
  empty replay with no callback; keep host storage out of libmcp.
- [x] 5.4 Add hermetic raw JSON-RPC and loopback C ABI tests for definitions,
  records, matching, replay, truncation, queue bounds, cancellation, cleanup,
  and publish-after-stop behavior; exercise concurrent callbacks and bounded
  stop.
- [x] 5.5 Run focused build/tests, comment lints, review with `code-review`, log
  defects, and update all plan copies.

Phase prompt: implement only Phase 5, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 5 evidence (2026-12-31):

- Implemented the generic Events engine in `core/framework/libmcp/src/events.rs`:
  `events_json` definitions validation (`name`, `description`, object
  `inputSchema`, optional object `payloadSchema`, delivery default `["push"]`,
  duplicate names rejected, bounded strings/schemas/entry count), bounded
  publish record parsing (`eventId`, `name`, `timestamp`, object `data`,
  optional `cursor` defaulting to `eventId`, unknown fields and unregistered
  names rejected), live fanout with top-level JSON-equal argument filtering,
  bounded per-subscription queues and subscriber count with overflow
  termination, heartbeats, typed JSON-RPC request-key cancellation, shutdown
  and disconnect cleanup, `events/list`/`events/stream` request validation and
  notification parameter builders, and replay status validation (ordered
  records, `truncated`, active cursor matching the last event, `hasMore`
  requiring an advancing cursor, duplicate id/cursor rejection, page and event
  bounds).
- Wired `libmcp_server_publish_event` to parse and publish validated records to
  live matching streams and report `RUNTIME` when not running; kept event
  definitions in the server config.
- Wired the optional host replay callback with the settled C prototype in
  `core/framework/libmcp/src/ffi.rs`/`include/libmcp.h`, executed under the
  callback gate on blocking workers, copying borrowed strings before returning
  and containing panics; host storage/retention/dedup/ordering stays host-side;
  no callback yields empty replay and live events only. Added
  `io.modelcontextprotocol/events` capability advertisement and custom
  `events/list`/`events/stream` JSON-RPC handling with `active`, `event`,
  `heartbeat`, and `terminated` notifications carrying subscription-id metadata
  in `core/framework/libmcp/src/server.rs`.
- Added deterministic unit and C ABI tests covering definitions validation,
  publish validation, stream matching, bounded queues/overflow termination,
  heartbeats, cancellation, disconnect cleanup, replay pagination/status
  validation, empty replay, no-callback live-only behavior, callback failures,
  concurrent replay callbacks, and bounded stop; updated
  `core/framework/libmcp/README.md` with the Events engine and replay contract.
- Verification passed: `bazel build //core/framework/libmcp/... --jobs=1`;
  `bazel test //core/framework/libmcp:libmcp_unit_test //core/framework/libmcp:libmcp_test --jobs=1 --nocache_test_results --test_output=errors`
  passed 2/2 (20 unit tests and 16 C ABI tests);
  `bazel test //tools/lint/rust:no_comments //tools/lint/c:no_comments //tools/lint/starlark:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed 3/3; `bazel build //core/framework/... --jobs=1` passed;
  `bazel run //tools/lint/libpython_link:check --jobs=1` reported 5 allowed
  targets; `git diff --check` is clean; ownership/modes are `999:992`,
  directories `0770`, files `0660`; no dependency, crate, or tool version
  numbers were added to README or docs; the pre-existing modified
  `docs/defects/2026-12-26-libharness.md` was preserved.
- Review with `code-review` found no defects; the Harness defect log records
  `No defects found.` and what was checked.

## Phase 6: `libmcp` static archive, README, and archive verification [COMPLETE]

Implementation skills: `code-philosophy`, `api-contracts-philosophy`,
`testing-philosophy`. Review skill: `code-review`.
Depends on: Phases 3–5.
Defect log: Harness defects (`D-06-NN`).

- [x] 6.1 Add stripped static archive target (`libmcp.a`), header export, and
  repository README for `core/framework/libmcp`; ensure stripped output has no
  debug sections while retaining linkable `libmcp_*` symbols.
- [x] 6.2 Add root `pkg_tar` target `libmcp_linux_aarch64_musl` with
  `package_file_name = "libmcp-linux-aarch64-musl.tar.gz"` and exact members
  `lib/libmcp.a`, `include/libmcp.h`, `BUILD-INFO.txt` (no README), target
  compatibility with linux/aarch64/musl and public visibility.
- [x] 6.3 Add a hermetic archive test verifying exact membership/modes, no
  README, static AArch64 ELF/archive linkage, symbol presence, and header
  presence; do not add a link target depending on libpython.
- [x] 6.4 Run focused builds/tests, comment lints, review with `code-review`,
  log defects, and update all plan copies.

Phase prompt: implement only Phase 6, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 6 evidence (2026-12-31):

- Added `//core/framework/libmcp:libmcp_static` (`rust_static_library`) and
  `//core/framework/libmcp:libmcp_stripped` (`strip_archive` producing
  `libmcp.a` through pinned `llvm-strip --strip-unneeded`); kept
  `//core/framework/libmcp:include/libmcp.h` exported and left the static
  target free of `framework`/`libharness` dependencies.
- Added root `//:libmcp_build_info` and `//:libmcp_linux_aarch64_musl` `pkg_tar`
  with `package_file_name = "libmcp-linux-aarch64-musl.tar.gz"`, public
  visibility, linux/aarch64/musl compatibility, mode `0644`, and exact members
  `lib/libmcp.a`, `include/libmcp.h`, `BUILD-INFO.txt` with no README.
- Added hermetic `//tools/libmcp_archive:archive_test` covering exact
  membership/modes, content equality, no README, header declarations, ar
  archive and AArch64 ELF relocatable members, absence of `.debug*` sections,
  required defined global `libmcp_*` symbols, and two-line manifest shape; it
  is a pure Go test with no libpython link dependency. Updated
  `core/framework/libmcp/README.md` with archive layout, stripping, provenance,
  static linking, and verification details without dependency, crate, or tool
  version numbers.
- Verification passed: `bazel build
  //:libmcp_linux_aarch64_musl //core/framework/libmcp/... --jobs=1`;
  `bazel test //tools/libmcp_archive:archive_test --jobs=1
  --nocache_test_results --test_output=errors` passed 1/1; `bazel test
  //core/framework/libmcp:libmcp_unit_test //core/framework/libmcp:libmcp_test
  --jobs=1 --nocache_test_results --test_output=errors` passed 2/2;
  `bazel test //tools/lint/rust:no_comments //tools/lint/c:no_comments
  //tools/lint/starlark:no_comments //tools/lint/go:no_comments --jobs=1
  --nocache_test_results --test_output=errors` passed 4/4; `bazel build
  //core/framework/... --jobs=1` passed; `bazel test
  //tools/libharness_archive:archive_test --jobs=1 --nocache_test_results
  --test_output=errors` passed 1/1; `bazel run
  //tools/lint/libpython_link:check --jobs=1` reported 5 allowed targets;
  archive listing confirmed only the three files plus directory entries at mode
  `0644`; deps query confirmed no `framework`/`libharness` dependency;
  ownership/modes are `999:992`, directories `0770`, files `0660`;
  `git diff --check` is clean; no dependency, crate, or tool version numbers
  were added to README or docs; the pre-existing modified
  `docs/defects/2026-12-26-libharness.md` was preserved.
- Review with `code-review` found no defects; the Harness defect log records
  `No defects found.` and what was checked.

## Phase 7: `core/framework/libmcp-opencode` — DNS-SD resolver and discovery lifecycle [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: nothing for compilation; runs after Phase 6 in sequence.
Defect log: Harness defects (`D-07-NN`).

- [x] 7.1 Create `core/framework/libmcp-opencode/` TypeScript package with
  Bazel targets and README; keep the package free of Hue-specific constants.
- [x] 7.2 Implement the `node:dgram` DNS-SD resolver querying PTR/SRV/TXT/A
  records with bounded timeout and parsed service result (IPv4 addresses, port,
  TXT entries); reject malformed/truncated responses.
- [x] 7.3 Implement `ServiceDiscovery` retry/refresh lifecycle with abort,
  generation guard, scheduler seam, URL-change callback, and deterministic
  cleanup on stop/reload.
- [x] 7.4 Add Bun tests (through the pinned Bun Go test harness) with fake
  DNS/dgram seams covering parsing, timeout, retry until found, refresh,
  URL changes, abort, generation races, and cleanup; keep tests deterministic.
- [x] 7.5 Run focused build/tests, comment lints, review with `code-review`, log
  defects, and update all plan copies.

Phase prompt: implement only Phase 7, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 7 evidence (2026-12-31):

- Created `core/framework/libmcp-opencode/` with `BUILD.bazel`, `README.md`,
  `index.ts`, `scheduler.ts`, `resolver.ts`, `discovery.ts`, deterministic Bun
  tests (`resolver.test.ts`, `discovery.test.ts`, `test_support.ts`), and the
  pinned Bun Go test harness (`bun_test.go`, `helpers_test.go`); the package is
  a reusable library with no side-effectful plugin, no Hue constants, and no
  dependency or tool version numbers in documentation.
- Implemented the `node:dgram` DNS-SD resolver (`resolveMdnsService`) with
  PTR/SRV/TXT/A packet parsing and encoding, compressed-name and pointer-loop
  handling, malformed/truncated packet rejection, case-insensitive name
  matching with trailing-dot normalization, expected TXT subset matching,
  resolved IPv4 address collection, bounded timeout/attempts with an injectable
  timer scheduler, abort handling, socket factory seam, and an injectable
  loopback/query policy (`DEFAULT_MDNS_QUERY_POLICY`).
- Implemented `ServiceDiscovery` with retry until first match, periodic refresh,
  URL-change callbacks, idempotent start/stop, abort of in-flight resolution,
  generation guard, deterministic timer cleanup, callback-failure retry, and
  scheduler seam.
- Added deterministic fake-socket/fake-scheduler Bun tests covering resolver
  parsing and malformed packets, injected query policy, matching and TXT
  validation, timeout/attempt bounds, abort, retry, refresh, URL changes,
  generation races, callback failure, and cleanup.
- Verification passed: bootstrap
  `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status --jobs=1`;
  `bazel build //core/framework/libmcp-opencode/... --jobs=1`;
  `bazel test //core/framework/libmcp-opencode:bun_test --jobs=1 --nocache_test_results --test_output=errors`
  passed; `bazel test //tools/lint/starlark:no_comments //tools/lint/go:no_comments //tools/lint/c:no_comments //tools/lint/rust:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed 4/4; `git diff --cached --check` is clean; ownership/modes are
  `999:992`, directories `0770`, files `0660`; no Hue service identity, name,
  TXT, or automation constants; the pre-existing modified
  `docs/defects/2026-12-26-libharness.md` was preserved.
- Review with `code-review` found one fixed Low lifecycle defect (`D-07-01`);
  no open Critical or High defects remain.

## Phase 8: `libmcp-opencode` plugin factory, JS bundle, archive, and release wiring [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phases 6 and 7.
Defect log: Harness defects (`D-08-NN`).

- [x] 8.1 Implement `createMcpDiscoveryPlugin` with the settled required/optional
  options/defaults, immediate synchronous `ctx.mcp.transform` registration with
  mutable URL, scope-owned background discovery loop, initial retry until found,
  periodic re-resolve, `ctx.mcp.reload()` on URL change, and cleanup returning
  from setup/reload; rely on supplied `buildUrl` for address/path policy.
- [x] 8.2 Export the factory and reusable helpers from the package entrypoint;
  add mocked-context Bun tests for options defaults, registration, URL update,
  reload on change, retry, cleanup, and no Hue constants.
- [x] 8.3 Bundle with `opencode_bundle` and pinned Bun into
  `libmcp-opencode.js`; add root `pkg_tar` target `libmcp_opencode` with
  `package_file_name = "libmcp-opencode.tar.gz"` containing only
  `libmcp-opencode.js` and `BUILD-INFO.txt` (no README), plus bundle/archive
  tests.
- [x] 8.4 Add `//:libmcp_linux_aarch64_musl` and `//:libmcp_opencode` to
  `//:publish` and to `tools/dot-opencode/plugins/harness-release` targets,
  docs/skill/tests; stage with `bazel run //tools/dot-opencode:stage` if the
  active session needs updated tools.
- [x] 8.5 Run focused build/tests, comment lints, review with `code-review`, log
  defects, and update all plan copies.

Phase prompt: implement only Phase 8, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 8 evidence (2026-12-31):

- Implemented `createMcpDiscoveryPlugin(options)` in
  `core/framework/libmcp-opencode/plugin.ts` with required `serverName`,
  `serviceType`, `instanceName`, and `buildUrl(service)`, optional `expectedTxt`
  (default `{}`), `lookupTimeoutMs` (1000), `retryIntervalMs` (2000), and
  `refreshIntervalMs` (30000), plus deterministic `scheduler` and
  `resolveService` seams. The module has no default export and no import-time
  side effects; each `setup(ctx)` owns independent state, validates options and
  `ctx.mcp`, registers the transform immediately with a mutable URL (removing
  the server when unavailable), retries until discovery succeeds, refreshes
  periodically, updates the URL and calls `ctx.mcp.reload()` only on change,
  keeps the previous URL and retries when reload fails, and returns an
  idempotent cleanup that stops timers, aborts an in-flight lookup, and disposes
  the transform registration. The library contains no Hue constants, service
  identity, automation, or session behavior.
- Exported the factory and reusable helpers from
  `core/framework/libmcp-opencode/index.ts`; added deterministic Bun tests in
  `plugin.test.ts` with mocked context, automation, scheduler, and discovery
  seams covering option defaults/validation, immediate registration, retry and
  refresh intervals, URL updates and reloads, reload-failure rollback, cleanup,
  repeated cleanup, multiple setups, and no default plugin or automation side
  effects.
- Added `//core/framework/libmcp-opencode:libmcp_opencode` through the existing
  `opencode_bundle` rule with pinned Bun, `bun build` Node ESM output
  `libmcp-opencode.js`, and external `node:dgram` (no esbuild dependency or
  toolchain and no npm dependency). Added `//:libmcp_opencode` `pkg_tar` with
  `package_file_name = "libmcp-opencode.tar.gz"` containing only
  `libmcp-opencode.js` and `BUILD-INFO.txt` (no README) at mode 0644, plus
  `bundle_test` and `//tools/libmcp_archive:opencode_archive_test` membership,
  mode, content, manifest, export, and no-Hue-constant checks.
- Added `//:libmcp_linux_aarch64_musl` and `//:libmcp_opencode` to
  `//:publish`, `tools/dot-opencode/plugins/harness-release` targets, tool
  descriptions, README, workflow skill, and tests; updated root and package
  READMEs without dependency, crate, or tool version numbers. No tag, push,
  release, or publish was run.
- Verification passed:
  `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status --jobs=1`;
  `bazel build //core/framework/libmcp-opencode/... //:libmcp_opencode //tools/libmcp_archive:all //core/framework/... //tools/dot-opencode/... --jobs=1`;
  `bazel test //core/framework/libmcp-opencode:bun_test //core/framework/libmcp-opencode:bundle_test //tools/libmcp_archive:opencode_archive_test //tools/dot-opencode/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 6/6;
  `bazel test //tools/libmcp_archive:archive_test //third_party:third_party_verification --jobs=1 --nocache_test_results --test_output=errors`
  passed 217/217;
  `bazel test //tools/lint/starlark:no_comments //tools/lint/go:no_comments //tools/lint/c:no_comments //tools/lint/rust:no_comments --jobs=1 --nocache_test_results --test_output=errors`
  passed 4/4; `bazel run //tools/lint/libpython_link:check --jobs=1`
  reported 5 allowed targets; `bazel query 'deps(//:publish)'` includes both
  libmcp targets; a Python tarfile listing confirmed `BUILD-INFO.txt` and
  `libmcp-opencode.js` only at mode 0644 with no README; new and changed
  TypeScript files were scanned and are comment-free; `git diff --check` is
  clean; ownership/modes are `999:992`, directories `0770`, files `0660`; the
  pre-existing modified `docs/defects/2026-12-26-libharness.md` was preserved.
- Review with `code-review` found no defects; the Harness defect log records
  `No defects found.` and what was checked.

## Phase 9: Harness release and published artifact verification (approval checkpoint) [COMPLETE]

Implementation skills: `code-philosophy`, `api-contracts-philosophy`,
`testing-philosophy`. Review skill: `code-review`.
Depends on: Phases 1–8.
Defect log: Harness defects (`D-09-NN`).

- [x] 9.1 Run the canonical Harness verification gate before release:
  `bazel build //...` and canonical test command plus `bazel run //tools:verify`,
  with `--jobs=1`/`--jobs=2` serialization where host memory requires it; record
  exact results.
- [x] 9.2 Run the `harness-release-workflow` in order to commit/bump/build/publish
  the release; never bypass preflight or fake tags. Do not upload to GitHub
  without separate approval.
- [x] 9.3 Verify both published archives in `~/Downloads`: exact member sets, no
  README, SHA-256 values, and that `libmcp.a`/`libmcp.h` and
  `libmcp-opencode.js` match the release targets; record tag, commit, archive
  names, and hashes in the plan for Phase 10.
- [x] 9.4 Review release evidence, log defects/none, and update all plan copies.

Phase prompt: implement only Phase 9; verify, review, classify/log defects, and
report exact commands/results.

Phase 9 evidence (2026-12-31):

- Canonical pre-release verification gate (all passed):
  - `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status --jobs=1`
    passed.
  - `bazel build //... --jobs=1` passed (700 targets, 24 total actions, 209.997s)
    after the first attempt failed in the static link of
    `//core/tools/python_eval:python_eval_suite_test` under host memory pressure
    (`D-09-01`). An idle `hue-lights` Bazel server was shut down to free memory;
    no code change was needed.
  - `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/... --jobs=1 --nocache_test_results --test_output=errors`
    passed 300/300 tests (09:11:58Z–09:14:21Z).
  - `bazel run //tools:verify --jobs=1` passed 298/298 tests (cached) and the
    libpython link guard reported 5 allowed targets (09:14:21Z–09:14:34Z).
- Release preparation and history correction: the user merged the P1–P9 stack
  into Harness `main` and resumed the completion goal. The three commits then on
  Harness `main` that carried the assistant identity were rewritten with the
  configured `CmposerBot` identity as `c309a81` (defect log registration),
  `a3654a4` (Phase 9 evidence), and `983f9c5` (Hue Lights P10 plan sync); the
  rewritten `main` was force-updated on `origin` and `github`. The previous
  release tag/release were removed and `v0.3.40` was re-released at the
  corrected HEAD commit `983f9c5f22d469b88311f4d06240777689fc646f`.
- Release workflow (re-release):
  - `bazel run //:bump_version -- patch` reported
    `bumping v0.3.39 -> v0.3.40 (patch)`, created annotated tag `v0.3.40` at
    commit `983f9c5f22d469b88311f4d06240777689fc646f` (tag object
    `b3e773638bcd2dceb81842b2b59061f90b2c0ccc`), and pushed the tag to
    `origin` and `github`.
  - `bazel build --workspace_status_command=/bin/true //third_party/workspace-tools:workspace_status --jobs=1`
    passed; `bazel build --config=release --jobs=1 //:harness_opencode_arm64_deployment //:libharness_linux_aarch64_musl //:libmcp_linux_aarch64_musl //:libmcp_opencode`
    passed; `bazel run --config=release --jobs=1 //:publish` passed and
    published all four release archives to `/root/Downloads`.
  - GitHub release `v0.3.40` was created with the `libharness`, `libmcp`, and
    `libmcp-opencode` archive assets for the Hue Lights Phase P10 pin.
- Published artifact provenance (SHA-256 reported by publish and recomputed):
  - `/root/Downloads/libmcp-linux-aarch64-musl-v0.3.40.tar.gz`
    SHA-256 `7ea6af4be782ce22594f93ad0a5ee5112ee03a891ac71f24499fc3a351fc1ebd`;
    exact tar members `BUILD-INFO.txt` (0644), `include/` (0755),
    `include/libmcp.h` (0644), `lib/` (0755), `lib/libmcp.a` (0644), with no
    README; hash matches `bazel-bin/libmcp-linux-aarch64-musl.tar.gz`.
  - `/root/Downloads/libmcp-opencode-v0.3.40.tar.gz`
    SHA-256 `ee48f70f824ff91fdf3dead2348e2bcee7c9554984ac1650c98b00dd4edbf218`;
    exact tar members `BUILD-INFO.txt` (0644) and `libmcp-opencode.js` (0644),
    with no README; hash matches `bazel-bin/libmcp_opencode.tar.gz`.
  - `/root/Downloads/libharness-linux-aarch64-musl-v0.3.40.tar.gz`
    SHA-256 `1b8932dc39fc898392b081f7bf146fdfdc493ccd4206d1d96a0a28cc22292601`.
  - `/root/Downloads/harness-opencode-arm64-deployment-v0.3.40.tar.gz`
    SHA-256 `8223e4d716cd111f35cb2766231fc81e4c5fde6b52d5a2c88f05bc6d41fc77c8`.
- P9.4 review: annotated tag and commit are at release HEAD, `main`,
  `origin/main`, and `github/main` match, both libmcp archives have exact
  expected membership, no README, expected modes, and hashes matching the release
  targets; GitHub release `v0.3.40` carries the three release assets used by
  Phase 10. `D-09-01` remains the only Phase 9 defect (Info, fixed); no new
  defects were found.

## Phase 10: Hue Lights — combined `third_party/libmcp` pin [COMPLETE]

Implementation skills: `code-philosophy`, `api-contracts-philosophy`,
`testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 9 published Harness release.
Defect log: Hue Lights defects (`D-10-NN`).

- [x] 10.1 Create `third_party/libmcp/` with combined `pin.json` for `library`
  and `opencode` entries (upstream URLs, archive SHA-256, relative member paths
  and member SHA-256, strip prefixes, owner_repo/asset metadata).
- [x] 10.2 Implement `libmcp-module-extension.bzl` validation (required fields,
  lowercase-hex checksums, https URLs, asset/basename matching, relative paths)
  and download/extract both archives; render `libmcp` cc_library/cc_import and
  `libmcp_opencode` file target.
- [x] 10.3 Add `third_party/libmcp/BUILD.bazel` public aliases
  `//third_party/libmcp:libmcp` and `//third_party/libmcp:libmcp_opencode`,
  export pin/extension files, register in `MODULE.bazel`, and add third-party
  verifier/pin-overlay coverage for both archives/members.
- [x] 10.4 Verify `@libmcp//:libmcp`, `@libmcp//:libmcp_opencode`, checksum
  tamper failures, `bazel test //third_party:third_party_verification --jobs=1 --nocache_test_results --test_output=errors`,
  and `bazel build //third_party/libmcp/... --jobs=1`.
- [x] 10.5 Review with `code-review`, log defects, and update all plan copies
  (no version numbers added to Hue README/docs).

Phase prompt: implement only Phase 10, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 10 evidence (2026-12-31):

- Added `third_party/libmcp/pin.json` as one combined pin with `library` and
  `opencode` entries holding the published Harness release asset URLs and
  checksums, strip prefixes, owner_repo/asset metadata, and relative member
  paths plus per-member SHA-256 values.
- Added `third_party/libmcp/libmcp-module-extension.bzl`: validates required
  fields, lowercase-hex checksums, https URLs, owner_repo shape, asset/basename
  matching, and relative strip-prefix/member paths (rejecting absolute,
  backslash, dot, dot-dot, and empty components); downloads and extracts both
  archives with Bazel-native rules, verifies each member with a Bazel-native
  file-URL download checksum, deletes staging directories, and renders
  `@libmcp//:libmcp` (`cc_import`/`cc_library` with `include/libmcp.h`) and
  `@libmcp//:libmcp_opencode` (filegroup).
- Added `third_party/libmcp/BUILD.bazel` exporting the pin/extension and public
  aliases `//third_party/libmcp:libmcp` and `//third_party/libmcp:libmcp_opencode`;
  registered the extension and `use_repo` in `MODULE.bazel`; updated
  `MODULE.bazel.lock`; added a version-free `third_party/README.md` paragraph;
  extended `third_party/verifier.go` and `third_party/verifier_test.go` with
  combined-pin validation and 24 positive/negative cases.
- Verification passed:
  `bazel build //third_party/libmcp/... --jobs=1` (2 targets);
  `bazel build @libmcp//:libmcp @libmcp//:libmcp_opencode --jobs=1` (2 targets);
  `bazel query '//third_party/libmcp:all'` returned both public aliases;
  `bazel test //third_party:third_party_verification --jobs=1 --nocache_test_results --test_output=errors`
  passed 129/129 including `//third_party:verify_libmcp`;
  `bazel test //third_party:verifier_test //third_party:pin_overlay_test --jobs=1 --nocache_test_results --test_output=errors`
  passed 2/2; `bazel test //tools/lint/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 3/3; `git diff --check` clean. Real checksum tamper runs (each exit 1,
  restored pin rebuilt) failed on the library archive, the opencode archive, the
  library binary member, and the opencode file member; a negative absolute
  member-path pin failed with the relative-path validation error.
- `code-review` found and fixed three Low defects (`D-10-01` deterministic
  duplicate-member diagnostics, `D-10-02` verifier path-component validation
  parity, `D-10-03` verifier combined-pin name parity); no open Critical or High
  defects remain. Comment-free sources, `999:992` ownership, `0660` files, and
  `0770` directories were verified; no push, tag, publish, deploy, or service
  restart occurred.

## Phase 11: Hue Lights — migrate `core/mcp` server runtime to `libmcp` C ABI [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phase 10.
Defect log: Hue Lights defects (`D-11-NN`).

- [x] 11.1 Add small Rust FFI declarations/wrappers in `core/mcp` for the
  published `libmcp.h` contract and link `//third_party/libmcp:libmcp`; keep
  Hue-specific CLI, env validation, bridge resolution, scheduler owner lock,
  state paths, bootstrap seeding, and shutdown ordering in Hue code.
- [x] 11.2 Replace Hue's generic HTTP listener/server/tool bridge/mDNS
  implementation with libmcp `new`/`start`/`stop`/`free`: supply OpenAI-style
  Hue `core/tools` definitions, executor callback using existing Hue tool
  execution/redaction/outcome envelope and full `_meta` origin stamping,
  `max_concurrent_tool_calls = 1`, service record (`_hue-lights-mcp._tcp`,
  instance `Hue Lights MCP`, TXT `path=/mcp` `v=1`), and loopback/port defaults.
- [x] 11.3 Remove or retire `core/mcp/src/advertisement.rs` and generic server
  runtime code no longer owned by Hue; retain Hue-specific modules; add `/health`
  behavior through libmcp and keep the systemd unit process-liveness-only.
- [x] 11.4 Update `core/mcp` tests (including `mcp_test`, `advertisement_test`,
  `e2e_test`) for the C ABI lifecycle, health readiness, mDNS identity/TXT/port,
  tool list/call parity and `_meta`, no secret leaks, and preserve existing Hue
  server behavior; build `//core/mcp:hue-lights-mcp` statically and run focused
  tests `--jobs=1 --nocache_test_results --test_output=errors`.
- [x] 11.5 Review with `code-review`, log defects, and update all plan copies.

Phase prompt: implement only Phase 11, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 11 evidence (2026-12-31):

- Added `core/mcp/src/libmcp.rs` with small Rust FFI declarations/wrappers for
  the published `libmcp.h` status values, options, tool executor and event
  replay callbacks, and `new`/`start`/`port`/`stop`/`publish_event`/`free` and
  string-free calls; `//core/mcp:hue_mcp` links the published
  `//third_party/libmcp:libmcp` target through normal Rust dependencies.
- Added deterministic `-Cmetadata=huemcp` in `.bazelrc` so Hue crate symbols do
  not collide with the prebuilt static `libmcp` archive; the accepted trade-off
  is a repository-wide Rust metadata salt that keeps the C ABI archive
  link-compatible without `--allow-multiple-definition`.
- Replaced the generic server runtime in `core/mcp/src/server.rs` with libmcp
  `new`/`start`/`stop`/`free`: Hue supplies JSON tool definitions from
  `hue_tools::tool_definitions`, an executor callback preserving
  `execute_json_with_job_origin`, full `_meta` origin parsing,
  `BridgeTrustConfig::redact`, and the existing outcome envelope, plus
  `max_concurrent_tool_calls = 1`, loopback `127.0.0.1` and port defaults,
  `/health` provided by libmcp, and the service record identity (`_hue-lights-mcp._tcp`
  service type, `Hue Lights MCP` instance, host name, `path=/mcp` and `v=1` TXT)
  in `core/mcp/src/service.rs`; deleted `core/mcp/src/advertisement.rs` and
  retired generic HTTP listener/tool-bridge/mDNS protocol code.
- Preserved startup fail-fast ordering (bridge resolution, state paths, loopback
  preflight bind held through logger/harness startup, notifier startup, then
  libmcp bind/health/mDNS start) and shutdown ordering (notifier stop, libmcp
  stop, harness shutdown) with callback state kept alive across stop/free; the
  preflight bind is released just before libmcp starts and a residual bind race
  fails cleanly through libmcp bind error normalization. Hue scheduler
  notification store, redaction, event record construction, origin routing, and
  replay planning remain in Hue code and are bridged through libmcp event
  definitions, publish, and replay callbacks; callback results use thread-local
  owned strings with unwind guards.
- Updated `core/mcp/tests/mcp_test.rs`, `advertisement_test.rs`, `e2e_test.rs`,
  `events_test.rs`, and `notifier_test.rs` for libmcp lifecycle, `/health`
  readiness, resource release, service identity/TXT, tool list/call parity,
  `_meta` origin stamping, no secret leaks, and existing Hue behavior.
- Verification passed:
  `bazel build //core/mcp/... --jobs=1` (15 targets);
  `bazel test //core/mcp/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 7/7 (`advertisement_test`, `cli_test`, `e2e_test`, `events_test`,
  `image_test`, `mcp_test`, `notifier_test`);
  `bazel test //tools/lint/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 3/3; `git diff --check` clean. `//core/mcp:hue-lights-mcp` builds as a
  static stripped binary and `//core/mcp:image_test` verifies the static
  AArch64 executable and scratch image.
- `code-review` found and fixed `D-11-01` duplicate Rust runtime symbols from
  linking the prebuilt `libmcp` archive, `D-11-02` startup ordering/mDNS
  readiness, `D-11-03` stop retry semantics in the FFI wrapper, and `D-11-04`
  event test heartbeat contract mismatch; no open Critical or High defects
  remain. Comment-free sources, `999:992` ownership, `0660` files, and `0770`
  directories were verified; no push, tag, publish, deploy, or service restart
  occurred; the local commit was made only after verification.

## Phase 12: Hue Lights — migrate scheduler events, notifier, and replay to `libmcp` [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phase 11.
Defect log: Hue Lights defects (`D-12-NN`).

- [x] 12.1 Supply the Hue event type definition
  (`hue.scheduled_job.finished`, delivery push, input schema `{session_id}`, and
  payload schema) through libmcp `events_json`; remove Hue's generic Events
  protocol/custom JSON-RPC implementation.
- [x] 12.2 Retain Hue's scheduler notification store/notifier/replay planning
  as host code; publish notifications through `libmcp_server_publish_event`
  (eventId/cursor = notification ID, redaction/size bounds, metadata, origin
  session routing) and adapt replay through the libmcp replay callback preserving
  pending+delivered retention, cursor truncation `active`/`truncated`, and
  no-origin acknowledgement without an event.
- [x] 12.3 Update `core/mcp` tests (`events_test`, `notifier_test`, `e2e_test`)
  to cover event definitions, stream matching, publish, replay, truncation,
  concurrency/callback thread-safety, cleanup, and scheduler end-to-end flow via
  loopback TLS bridge fixtures.
- [x] 12.4 Build/test `//core/mcp/... --jobs=1 --nocache_test_results --test_output=errors`,
  run comment lints, review with `code-review`, log defects, and update all
  plan copies.

Phase prompt: implement only Phase 12, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 12 evidence (2026-12-31):

- P12.1: `core/mcp/src/events.rs` supplies the single
  `hue.scheduled_job.finished` definition (push delivery, `{session_id}` input
  schema, and top-level payload schema) to libmcp through `events_json`;
  `core/mcp/src/server.rs` passes it at startup and keeps no generic Events hub,
  stream framing, or custom JSON-RPC implementation (the pre-migration hub and
  JSON-RPC code was removed; only Hue-specific event record construction,
  bounds, redaction, origin extraction, and replay planning remain).
- P12.2: Hue host code retains the scheduler notification store, notifier wake
  loop, redacted bounded frame construction, replay planning, pending/delivered
  retention, and cursor truncation. Valid-origin notifications publish through
  `libmcp_server_publish_event` with event ID and cursor equal to the scheduler
  notification ID, bounded metadata/text/data, session payload routing, and no
  secret leakage; no-origin and malformed-origin notifications are acknowledged
  without emitting an event. Replay is adapted through the libmcp replay
  callback with `events` plus `status` cursor/truncated/hasMore fields and
  acknowledges only returned pending notification IDs. Accepted trade-off:
  libmcp publish reports acceptance rather than a subscriber count, so
  acknowledgement follows an accepted publish while both pending and delivered
  notifications remain retained for replay; notifier publish/build failures are
  surfaced with redacted diagnostics instead of being swallowed, and not-ready
  startup states stay pending without error noise.
- P12.3: `core/mcp/tests/events_test.rs` continues to cover event definitions,
  committed fixture stream messages, matching-session filtering, publish,
  replay, pruned-cursor truncation, live-after-replay, cancellation, and
  disconnect cleanup, and adds concurrent multi-stream replay, cancellation, and
  shutdown listener cleanup coverage. `core/mcp/tests/notifier_test.rs` covers
  routing, redaction/size bounds, replay planning, wake/shutdown, concurrent
  store reads, and adds not-ready retry and concurrent replay/notifier thread
  safety coverage. `core/mcp/tests/e2e_test.rs` covers the scheduler end-to-end
  flow through loopback TLS bridge fixtures (tool call, event delivery, payload
  contract, replay, truncation, no-origin acknowledgement, no leaks) and checks
  the live `events/list` definition.
- Verification passed: `bazel build //core/mcp/... --jobs=1` (15 targets);
  `bazel test //core/mcp:events_test //core/mcp:notifier_test //core/mcp:e2e_test --jobs=1 --nocache_test_results --test_output=errors`
  passed 3/3; `bazel test //core/mcp/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 7/7; `bazel test //tools/lint/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 3/3; `git diff --check` clean.
- `code-review` found and fixed `D-12-01` swallowed publish/build errors and
  dead pre-libmcp sink contract, `D-12-02` duplicated event record JSON shaping
  between publish and replay, and `D-12-03` missing explicit concurrency,
  not-ready retry, and cleanup coverage; no open Critical or High defects remain.
  Changed sources are comment-free with owner:group `999:992` and mode `0660`;
  documentation adds no dependency, crate, or tool version numbers; no push,
  tag, publish, deploy, or service restart occurred; the local commit was made
  only after verification.

## Phase 13: Hue Lights — migrate OpenCode plugin to `libmcp-opencode` [COMPLETE]

Implementation skills: `code-philosophy`, `internal-logic-philosophy`,
`api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`.
Review skill: `code-review`.
Depends on: Phase 10 and Phase 12.
Defect log: Hue Lights defects (`D-13-NN`).

- [x] 13.1 Replace Hue's duplicated DNS-SD resolver and discovery lifecycle with
  the published `//third_party/libmcp:libmcp_opencode` bundle/module; keep Hue
  constants (`hue-lights`, `_hue-lights-mcp._tcp.local.`, `Hue Lights MCP`,
  expected TXT `path=/mcp`/`v=1`, loopback `buildUrl`) and automation/session
  behavior in `core/opencode-plugin/hue-lights-mcp/`.
- [x] 13.2 Adapt the plugin Bazel/`opencode_bundle` wiring so the Hue entrypoint
  consumes the pinned shared bundle (for example a verified Bun alias/import
  path) while producing the same installable `index.js`; keep deployment path
  `/var/lib/opencode/plugins/hue-lights-mcp/index.js` unchanged.
- [x] 13.3 Preserve context-hook automation instruction, per-session automation
  name/cleanup, event contract fixture, and reload scope cleanup; update Bun
  tests (`plugin`, `automation`, `contract`, bundle tests) and remove obsolete
  resolver/discovery tests or retarget them to the shared library tests.
- [x] 13.4 Verify `bazel build //core/opencode-plugin/hue-lights-mcp/... --jobs=1`,
  focused Bun/bundle tests with `--nocache_test_results --test_output=errors`,
  comment lints, review with `code-review`, log defects, and update all plan
  copies.

Phase prompt: implement only Phase 13, verify, review, classify/log defects, and
report exact commands/results; stop if the gate fails.

Phase 13 evidence (2026-12-31):

- P13.1: `core/opencode-plugin/hue-lights-mcp/discovery.ts` is thin Hue
  configuration around the pinned shared `libmcp-opencode` factory imported as
  `libmcp-opencode`; it keeps the Hue server name `hue-lights`, service type
  `_hue-lights-mcp._tcp.local.`, instance `Hue Lights MCP`, expected TXT
  `path=/mcp`/`v=1`, and validated loopback URL `http://127.0.0.1:<port>/mcp`.
  Hue's duplicated DNS-SD resolver and discovery lifecycle (`resolver.ts`, the
  old `discovery.ts` lifecycle, and their obsolete tests) were removed;
  `index.ts` composes the shared factory plugin with the preserved context-hook
  automation instruction and `session.deleted` cleanup.
- P13.2: `tools/dot-opencode/bundle.bzl` adds an optional `aliases` attribute to
  `opencode_bundle` that generates a deterministic Bun tsconfig override
  mapping a module specifier to the single file produced by a label (failing
  analysis otherwise) and passes it as an action input. The Hue plugin maps
  `libmcp-opencode` to the pinned `//third_party/libmcp:libmcp_opencode` bundle
  and still produces `index.js`; the release plugin and deployment path
  `/var/lib/opencode/plugins/hue-lights-mcp/index.js` are unchanged.
- P13.3: `automation.ts` automation name/instruction/cleanup behavior is
  unchanged; `index.ts` preserves the context hook, per-session automation
  checks, `session.deleted` subscription, a single scope cleanup for discovery,
  hook, and event state, and the server registration flow. `plugin.test.ts`
  covers discovery config identity/TXT/loopback URL, URL-change reloads, and
  cleanup; `automation.test.ts`, `contract.test.ts` (committed server event
  fixture and Hue discovery identity), and bundle tests were updated; obsolete
  resolver and discovery lifecycle tests were removed in favor of the shared
  library tests, and `bun_test.go` supplies the pinned shared bundle through a
  generated tsconfig override.
- Verification passed: `bazel build --workspace_status_command=/bin/true
  //third_party/workspace-tools:workspace_status --jobs=1`;
  `bazel build //core/opencode-plugin/hue-lights-mcp/... --jobs=1` (4 targets);
  `bazel test //core/opencode-plugin/hue-lights-mcp/... --jobs=1
  --nocache_test_results --test_output=errors` passed 2/2;
  `bazel test //tools/lint/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 3/3;
  `bazel test //tools/dot-opencode/... //tools/release:deployment_archive_test --jobs=1 --nocache_test_results --test_output=errors`
  passed 4/4; `git diff --check` clean.
- `code-review` found no defects; comment-free sources, owner:group `999:992`
  with mode `0660`, documentation without dependency or tool version numbers,
  and unchanged deployment path were verified; no push, tag, publish, deploy,
  or service restart occurred; the local commit was made only after
  verification.

## Phase 14: Cross-repo end-to-end verification, documentation, and plan close [COMPLETE]

Implementation skills: `code-philosophy`, `api-contracts-philosophy`,
`testing-philosophy`. Review skill: `code-review`.
Depends on: Phases 1–13.
Defect logs: Harness defects (`D-14-NN` for Harness-side findings) and Hue
Lights defects (`D-14-NN` for Hue-side findings).

- [x] 14.1 Run consolidated hermetic end-to-end coverage across both repos: C ABI
  lifecycle/tools/health/mDNS/events/replay, Hue `core/mcp` e2e via loopback
  bridge fixtures, Hue plugin discovery/automation contract tests, and both
  release archive membership tests; document any opt-in live checks (Hue live
  bridge/MCP/OpenCode automation) as separate manual checks not in default gate.
- [x] 14.2 Sync repository docs in both repos (`core/framework/README.md`,
  `core/framework/libmcp/README.md`, `core/framework/libmcp-opencode/README.md`,
  Harness release README/skill, Hue `core/mcp/README.md`, Hue plugin README,
  `third_party/README.md`, deploy docs as affected); keep versions only in pins
  and avoid new dependency/tool version numbers in Hue docs.
- [x] 14.3 Run canonical Harness verification: `bazel build //...`, canonical
  tests `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/...`,
  and `bazel run //tools:verify` (use serial jobs where needed; record results).
- [x] 14.4 Run canonical Hue Lights verification: `bazel build //...`, canonical
  tests `bazel test //third_party/... //core/... //tools/... --jobs=1`, and
  `bazel run //tools:verify`; record exact results and any environment blocks.
- [x] 14.5 Audit both repos: changed file ownership/modes, comment-free sources,
  no shell scripts/new link targets depending libpython, no secrets in tests/logs,
  no unintended files; review full diff with `code-review`, append final defect
  findings to both defect logs, set plan status/phase to complete, and present
  the final report with remaining manual release/approval steps.

Phase prompt: implement only Phase 14 closeout; verify both repositories, review,
classify/log defects, update all plan copies, and report exact commands/results.

Phase 14 evidence (2026-12-31):

- P14.1: Consolidated hermetic coverage passed in both repositories. Harness
  `//core/framework/libmcp:libmcp_test` covers C ABI validation/defaults,
  lifecycle/health/readiness/shutdown, tools/list and `_meta` bridge, result
  shape and panic containment, mDNS validation and disabled behaviour, events
  capability/list/live streams/cancellation, and replay callback pagination and
  concurrency; `//tools/libmcp_archive:archive_test` and
  `//tools/libmcp_archive:opencode_archive_test` pass exact release archive
  membership/modes/provenance (no README);
  `//core/framework/libmcp-opencode:bun_test` and `:bundle_test` cover
  discovery/plugin factory tests and bundle exports. Hue
  `//core/mcp:e2e_test` covers the loopback TLS bridge fixture, tool-surface
  equality, mDNS identity, redaction/no secret leak, session origin stamping,
  scheduled-job firing and `hue.scheduled_job.finished` delivery, replay,
  truncation, and no-origin acknowledgement;
  `//core/opencode-plugin/hue-lights-mcp:bun_test` covers plugin discovery/TXT/
  loopback URL/reload and automation/contract tests, and `:bundle_test` covers
  bundle membership/constants. All above targets ran in the canonical test
  gates recorded below. Opt-in live checks remain manual and outside the
  default gate: Harness `LIBMCP_LIVE_MDNS=1`
  (`//core/framework/libmcp:libmcp_test` command in its README); Hue
  `HUE_MCP_LIVE_MDNS=1` (`//core/mcp:e2e_test` command in `core/mcp/README.md`),
  `HUE_LIVE_BRIDGE=1`/`HUE_LIVE_MUTATE=1` live bridge checks, and the live
  OpenCode automation flow in `core/opencode-plugin/hue-lights-mcp/README.md`.
- P14.2: Synchronized documentation in both repos. Harness
  `core/framework/README.md` now documents the standalone `libmcp` and
  `libmcp-opencode` deliverables and their independence from `framework` and
  `libharness`; `core/framework/libmcp/README.md` records the explicit manual
  `LIBMCP_LIVE_MDNS=1` command outside the default gate;
  `core/framework/libmcp-opencode/README.md`, Harness release README/skill,
  root README, and deploy README were reviewed and already match the archive
  layout, publish wiring, and mock-only test policy. Hue `core/mcp/README.md`
  now documents the `libmcp` FFI boundary and runtime ownership, libmcp
  listener/mDNS registration lifecycle, and the explicit manual live mDNS
  command; Hue plugin README, deploy README, and release tooling README were
  reviewed for shared-bundle consumption and the unchanged deployment path;
  `third_party/README.md` documents `core/mcp` linking
  `//third_party/libmcp:libmcp` and the plugin consuming
  `//third_party/libmcp:libmcp_opencode`, with the combined pin verification
  command; `tools/dot-opencode/README.md` documents the `opencode_bundle`
  `aliases` override. No new dependency, crate, or tool version numbers were
  added to Hue documentation; versions stay only in `pin.json` and pinned
  configuration.
- P14.3: Harness canonical verification passed: `bazel build //... --jobs=1`
  (700 targets, 18 actions); `bazel test //third_party/... //core/... //tools/...
  //deploy/... //plugins/... --jobs=1 --nocache_test_results --test_output=errors`
  passed 300/300; `bazel run //tools:verify --jobs=1` exited 0 with the
  libpython link guard reporting 5 allowed targets, `bazel build //...`
  success, and 298/298 tests passing (all cached after the canonical test run).
- P14.4: Hue Lights canonical verification passed: `bazel build //... --jobs=1`
  (366 targets, 150 actions); `bazel test //third_party/... //core/...
  //tools/... --jobs=1 --nocache_test_results --test_output=errors` passed
  180/180; `bazel run //tools:verify --jobs=1` exited 0 with `bazel build //...`
  success and 180/180 tests passing (cached after the canonical test run). No
  environment-blocked canonical command for this phase.
- P14.5: Audit passed in both repos. Changed Hue files use owner:group
  `999:992` with files `0660` and directories `0770`; the P10-P13
  root-owned/0644 files and `third_party/libmcp/` were normalized (`D-14-01`);
  Harness changed docs and all plan/defect copies use `999:992`/`0660`.
  Comment-free source lints passed (`//tools/lint/c:no_comments`,
  `//tools/lint/starlark:no_comments` in Hue; C, Go, Rust, and Starlark comment
  lints in Harness); `//tools/lint:no_sh` passed in both; no `WORKSPACE` exists
  in either repo; the Harness libpython link guard reported 5 allowed targets
  and no new link target; no secrets were found in tests/logs; no unintended
  files were added. `code-review` on the Phase 14 diff and migration audit
  found only Low findings (`D-14-01` in Harness defect log for the
  `core/framework` documentation gap; `D-14-01` ownership/modes and `D-14-02`
  Hue documentation sync in Hue Lights defect log), all fixed; no open
  Critical or High defect remains. All four plan copies are synchronized with
  `status: complete`, `phase: 14`, and this evidence; the local commits were
  made only after verification. Remaining steps require explicit
  user/orchestrator action: push the Hue branch, open/append the stacked PR
  with `Fixes #32`, create the Hue stack PR, and later run any separately
  approved Hue release/live checks; no push, tag, publish, deploy, service
  restart, or GitHub release upload was performed.

## Notes

- 2026-12-31: Plan created from the settled grilling decisions for `libmcp`,
  `libmcp-opencode`, and Hue Lights migration. The Harness release phase requires
  explicit user approval before commit/tag/push/publish; Hue Lights releases are
  not part of this plan.
