# libharness

`libharness` is the C ABI static library for the Harness agent framework. The
release archive is built for `linux/aarch64` musl with the repository's hermetic
LLVM toolchain and contains:

| Entry | Purpose |
| --- | --- |
| `lib/libharness.a` | Static archive exporting the C ABI |
| `include/libharness.h` | Matching C header |
| `BUILD-INFO.txt` | Stamped build provenance (`GIT_TAG` and `GIT_COMMIT`) |
| `README.md` | This document |

`lib/libharness.a` is the stripped release archive: `//core/framework:libharness`
is passed through the pinned `//third_party/llvm-strip:strip --strip-unneeded`,
which removes debug sections and unneeded symbols while preserving the global
symbols and archive indexes required by downstream static linking.
`//core/framework:libharness` remains available unstripped for local debugging.

The Bazel output basename is `libharness-linux-aarch64-musl.tar.gz`. The
publish tool inserts the validated release tag before `.tar.gz`, producing the
release asset name `libharness-linux-aarch64-musl-vX.Y.Z.tar.gz` in
`$HOME/Downloads`. Unstamped builds report `GIT_TAG=v0.0.0` and a 40-zero
commit and must not be published.

## C ABI

Include `libharness.h` from C or C++ (`extern "C"` is applied inside the
header). The header declares:

- Opaque `libharness_agent` handles.
- Status codes `LIBHARNESS_STATUS_OK` (0), `LIBHARNESS_STATUS_INVALID_ARGUMENT`
  (1), `LIBHARNESS_STATUS_CONFIG` (2), `LIBHARNESS_STATUS_RUNTIME` (3), and
  `LIBHARNESS_STATUS_PANIC` (4).
- Observer event constants `LIBHARNESS_EVENT_TEXT` (0),
  `LIBHARNESS_EVENT_REASONING` (1), `LIBHARNESS_EVENT_TOOL_CALL_STARTED` (2),
  `LIBHARNESS_EVENT_TOOL_CALL_FINISHED` (3), `LIBHARNESS_EVENT_TURN_FINISHED`
  (4), and `LIBHARNESS_EVENT_CONTEXT_PRUNED` (5).
- Agent lifecycle: `libharness_agent_new(options, out_agent, out_error_json)`
  and `libharness_agent_free(agent)`.
- Turns: `libharness_agent_run_turn(agent, user_content, out_report_json,
  out_error_json)`.
- Shared session runner: `libharness_session_run(options, out_exit_code,
  out_error_json)` with `libharness_session_options`, the injected
  `libharness_session_io` contract, and the trailing optional
  `external_message_next` / `external_message_ack` callback pair for idle
  synthetic messages.
- Configuration: `libharness_config_load(app_dir, config_path, bootstrap,
  out_config_json, out_error_json)` and path resolution
  `libharness_config_resolve_path(app_dir, config_path, out_path, out_error_json)`.
- Provenance: `libharness_build_info()`.
- String ownership: `libharness_string_free(text)`.

Every returned string (config JSON, resolved config path, build info, report JSON,
and error JSON) is owned by the library and must be released with
`libharness_string_free`.
Null is accepted by the free functions. Agent handles must be released with
`libharness_agent_free`. Callback-returned tool strings are copied before the
callback returns, so the caller keeps ownership of them.

Null or malformed arguments return structured error JSON through the error
out-pointer instead of invoking undefined behavior. Error JSON has the shape
`{"error":{"status":<int>,"code":"<code>","message":"<message>"}}`; errors never
include the configured `apiToken`. Rust panics crossing the ABI are contained
and reported as `LIBHARNESS_STATUS_PANIC` with an internal-error JSON payload.

## Creation options and callback contract

`libharness_agent_options` carries:

| Field | Contract |
| --- | --- |
| `config_json` | Shared common config JSON (`apiToken`, `baseUrl`, `model`, `systemPrompt`, context/budget limits, tool limits) |
| `tools_json` | JSON array of OpenAI-style `{"type":"function","function":{...}}` tool definitions with unique names; an empty array requires no executor |
| `tool_executor` | Tool callback for every named tool call; required when `tools_json` is non-empty |
| `observer` | Optional event callback; null drops events |
| `policy` | Optional policy callback; null allows every tool call |
| `user_data` | Opaque pointer passed unchanged to every callback |
| `initial_context` | Optional user-role context text sent after the system prompt and before history; null or empty means none |

Creation fails with structured non-secret error JSON when the initial context
plus the system prompt and tool definitions cannot fit the configured prompt
budget. Callbacks are synchronous and run on the thread calling
`libharness_agent_run_turn` or `libharness_agent_new`.

- `tool_executor(user_data, tool_name, arguments_json, out_is_error)` returns a
  NUL-terminated UTF-8 string. A non-zero `*out_is_error` marks the result as a
  tool error. A null return becomes a tool error, and invalid UTF-8 becomes a
  tool error. The returned string is copied immediately; the caller keeps
  ownership.
- `observer(user_data, event_type, payload_json)` receives JSON payloads:
  `{"delta":"..."}` for text and reasoning deltas, the pending tool call object
  for started/finished events (finished adds `content` and `is_error`), turn
  metadata for `LIBHARNESS_EVENT_TURN_FINISHED`, and
  `{"omitted_turns":...,"omitted_tokens":...}` for context pruning. Observer
  panics are ignored.
- `policy(user_data, tool_call_json, out_deny_reason)` returns `0` to allow a
  call or non-zero to deny it; on denial `*out_deny_reason` may point to a
  NUL-terminated UTF-8 reason string copied before the callback returns. A
  policy panic denies the call.

Panics in the tool executor or policy callback are contained: executor panics
become tool error results and policy panics deny the call.

## Session runner contract

`libharness_session_run(options, out_exit_code, out_error_json)` runs the shared
session runtime (theme, renderer, stats, editor/REPL, one-shot mode,
redaction, observer tee, and graceful/forced shutdown). It uses the same
strict `CommonConfig` JSON schema as `libharness_agent_new`, including the
five color fields and budget limits.

- `options` and `out_exit_code` must be non-null; `out_exit_code` is set to
  `0` before setup. A completed session returns `LIBHARNESS_STATUS_OK` with
  the session exit code (`0` normal/graceful shutdown, `1` write/input error,
  `130` forced shutdown) and no error JSON. Setup errors return a non-OK status
  (`INVALID_ARGUMENT`, `CONFIG`, `RUNTIME`, or `PANIC`) with structured
  non-secret error JSON and leave the exit code at `0`.
- `config_json` and `tools_json` are required. `tools_json` is a JSON array of
  OpenAI-style definitions with unique names; a non-empty array requires
  `tool_executor`. `tool_executor`, `policy`, and `observer_tee` use the same
  callback contracts as `libharness_agent_options`. `user_data` is passed
  unchanged.
- `initial_context` is optional (`null` or empty means none) and is validated
  against the prompt budget. `program_label` is required and must not be
  empty or whitespace-only. `one_shot_prompt` selects one-shot mode when
  non-null and must not be empty or whitespace-only; `null` selects the REPL.
- `redaction_secrets_json` is an optional JSON array of secret strings. The
  runner redacts `apiToken`, supplied secrets, rendered output, tool lines,
  stats, notices/errors, and observer tee JSON payloads with `[REDACTED]`.
- `build_info_json` is an optional JSON object for the reserved `build_info`
  tool that every session registers automatically. `null` means no downstream
  build info; a non-null value must be valid JSON (an empty string is invalid).
  "Provided" means the JSON object must contain non-empty string `version` and
  `commit`; `configPath` and
  `libharness` are reserved keys and `configPath` cannot be supplied through
  `build_info_json`. All other keys are emitted verbatim with any JSON value.
  Invalid JSON, non-object JSON, missing/empty `version` or `commit`, and
  reserved keys fail session setup with `LIBHARNESS_STATUS_INVALID_ARGUMENT`
  and stable non-secret errors that do not echo rejected values. Without
  `build_info_json` the tool returns only nested `libharness`. A `tools_json`
  entry named `build_info` fails session setup with `LIBHARNESS_STATUS_CONFIG`.
  The tool description is `Return build and configuration information for this
  harness.`, parameters are an empty object, non-object arguments return a tool
  error, and the tool is read-only (`parallel_safe = true`).
- `config_path` is an optional config file path. When non-empty it is emitted as
  `configPath` in the `build_info` tool output, independently of
  `build_info_json`. Only the path is reported; config file contents (including
  `apiToken`) are never included.
- `io` is optional. `null` uses the process stdio with the raw-mode TTY
  editor, terminal color checks, and process signal handlers. A non-null
  `libharness_session_io` must provide `write_output` and (in REPL mode)
  `read_line`; `is_tty` and `clear_screen` are optional and default to
  non-TTY and no-op. `read_line` returns `LIBHARNESS_READ_LINE` with borrowed
  NUL-terminated UTF-8 text, `LIBHARNESS_READ_EOF`, `LIBHARNESS_READ_SHUTDOWN`,
  or `LIBHARNESS_READ_ERROR` with optional text; `write_output` receives
  `LIBHARNESS_STREAM_STDOUT` or `LIBHARNESS_STREAM_STDERR` and non-zero fails
  with a write error. Callback text/bytes remain valid until the next callback
  or session end. Callback panics are contained as input/tool/policy/observer
  errors.
- `external_message_next` and `external_message_ack` are the trailing optional
  idle external-message hook. Both must be `null` or both non-null; a mismatched
  pair fails session setup with `LIBHARNESS_STATUS_INVALID_ARGUMENT` and a
  non-secret error naming both fields. `external_message_next(user_data)`
  returns either `null` when no message is pending or a borrowed NUL-terminated
  UTF-8 JSON frame; the library parses and validates the frame before the next
  callback. `external_message_ack(user_data, message_id)` returns `0` after a
  completed synthetic turn and non-zero on failure; the library calls it only
  after the model turn succeeds, with the original stable message ID, and
  leaves the message pending for host retry on a failed or cancelled turn. Callback
  panics are contained as non-secret runtime errors. Acknowledge the delivered
  message by removing it in the ack callback; a non-zero ack result reports an
  input error and exits the session with status `1`.
- The external-message frame is a bounded JSON object with exactly required
  fields: `id` (non-empty string, no control characters, at most 256 bytes),
  `source` (non-empty, no control characters, at most 128 bytes), `kind`
  (non-empty, no control characters, at most 128 bytes), `text` (non-empty
  UTF-8 string, at most 32768 bytes), and `metadata` (JSON object whose
  serialized size is at most 16384 bytes). The whole frame is at most 65536
  bytes. Unknown fields, malformed JSON, wrong types, empty values, oversized
  values, and invalid UTF-8 from the callback are rejected with stable
  non-secret errors prefixed `invalid external message frame: ` and never echo
  frame values.
- The hook is idle-only and interactive-REPL-only. The TTY editor and non-TTY
  stdin poll at the existing ~100 ms idle waits or when the optional wake
  descriptor is signaled. At a wake with notifications, the session starts a
  notification-only turn and promotes the whole pending batch at its first
  step; `external_message_next` is called repeatedly until it returns `null`, a
  duplicate already-delivered-unacknowledged ID, or an error, in host source
  order. When a non-TTY stdin line and pending notifications are both ready at
  an idle boundary, the line is read first and the notifications join that
  user turn's first model step. An injected `io.read_line` callback has no idle
  wait, so pending frames join the next user turn or are processed before the
  EOF exit. The hook never polls during an active model turn and never calls
  `external_message_next`, `external_message_ack`, or the wake bind callback in
  one-shot mode. Shutdown skips polling.
- The ack callback runs for every delivered ID only after the model step that
  first includes those synthetic messages succeeds, oldest first.
  A failed model step keeps the injected messages in history without
  re-injecting them, continues polling, and acknowledges them on the next
  successful step that includes them. A host error from `next` or `ack` is
  reported as an input error and ends the session with status `1`; a partial
  ack failure keeps the failed IDs for retry on the next successful step.
- Synthetic frames are injected as distinct messages and rendered as a user-role
  prompt labeled explicitly as a synthetic event, never as a normal user
  instruction:
  `[synthetic_event origin="external" source="..." kind="..." id="..." metadata={...}]\n<text>\n[/synthetic_event]`.
  Before the model step that includes a batch, each notification also prints a
  banner `[notification] <redacted text> · <completed_at UTC>` followed by the
  compact full frame, styled with `notificationColor` when the renderer has ANSI
  enabled. Existing user, assistant, and tool rendering is unchanged. The
  session redacts its configured secrets from the ID, source, kind, text, and
  metadata before adding the message to history or rendering it; the original
  ID is still used for acknowledgement.

Session setup (config, tools, program label, prompt, secrets, theme check,
and initial-context validation) completes before the runtime starts, so setup
errors produce no session output. With null `io`, process signal handlers are
installed around the session and the prior handlers/state are restored before
returning. Rust callbacks use unwind-capable `extern "C-unwind"` function
pointer types so panics are caught before crossing the ABI; C function
pointers are ABI-compatible and never unwind.

## Configuration and bootstrap

`libharness_config_load` loads, validates, and optionally bootstraps the shared
config schema:

- `app_dir` selects the application config directory and must be non-null and
  non-empty.
- A non-null `config_path` is an explicit file-path override. Null resolves
  `$XDG_CONFIG_HOME/<app_dir>/config.json`, then
  `$HOME/.config/<app_dir>/config.json`.
- Non-zero `bootstrap` allows interactive TTY bootstrap, prompting for the
  optional `apiToken` and `baseUrl`, validating before writing, and writing the
  config atomically with mode `0600`. Zero loads an existing file only.
- Missing files on non-TTY stdin fail with structured `LIBHARNESS_STATUS_CONFIG`
  error JSON without prompting or writing. Invalid configs fail without
  writing. No error exposes token values.

On success the config JSON is returned through `out_config_json`.

`libharness_config_resolve_path(app_dir, config_path, out_path, out_error_json)`
uses the same resolution rules without reading, checking existence of, or
canonicalizing the file: a non-null override is returned unchanged, otherwise
`$XDG_CONFIG_HOME/<app_dir>/config.json` then
`$HOME/.config/<app_dir>/config.json`. `out_path` must be non-null and receives
an owned string released with `libharness_string_free`. Invalid arguments return
`LIBHARNESS_STATUS_INVALID_ARGUMENT`; missing environment or an empty override
returns `LIBHARNESS_STATUS_CONFIG`; errors use structured non-secret JSON.

## Build info

`libharness_build_info()` returns an owned JSON string
`{"version":"...","commit":"..."}`. Values come from the Bazel stable workspace
status through `//rules:build_info.bzl`: unstamped builds report version
`0.0.0` and a 40-zero commit, while `--config=release` builds propagate the
validated release tag version and commit.

Every `libharness_session_run` session registers the reserved `build_info` tool.
Its output is
`{"version","commit","configPath"?,"libharness":{"version","commit"},...extras}`,
where the nested `libharness` stamp comes from libharness's own compile-time
build info and `version`/`commit`/extras come from `build_info_json` when given.

## Static linking on musl Linux aarch64

The archive is built for the `aarch64-unknown-linux-musl` target and bundles
its Rust and native dependencies. Link it with an aarch64 musl C/C++ toolchain,
placing the archive after your own object files:

```sh
aarch64-linux-musl-gcc -static -Iinclude app.c -Llib -lharness -lpthread -lm -o app
```

Clang/LLD users can target the same platform directly:

```sh
clang --target=aarch64-unknown-linux-musl --sysroot=<musl-sysroot> -static \
  -Iinclude app.c -Llib -lharness -lpthread -lm -o app
```

If a linker requires the archive path explicitly, pass `lib/libharness.a` in
the same position as `-Llib -lharness`. Include `libharness.h` with
`-Iinclude`, and link with a static musl runtime for a static aarch64 binary.
