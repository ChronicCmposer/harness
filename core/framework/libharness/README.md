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
- Configuration: `libharness_config_load(app_dir, config_path, bootstrap,
  out_config_json, out_error_json)`.
- Provenance: `libharness_build_info()`.
- String ownership: `libharness_string_free(text)`.

Every returned string (config JSON, build info, report JSON, and error JSON)
is owned by the library and must be released with `libharness_string_free`.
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

## Build info

`libharness_build_info()` returns an owned JSON string
`{"version":"...","commit":"..."}`. Values come from the Bazel stable workspace
status through `//rules:build_info.bzl`: unstamped builds report version
`0.0.0` and a 40-zero commit, while `--config=release` builds propagate the
validated release tag version and commit.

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
