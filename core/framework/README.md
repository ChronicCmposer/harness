# core/framework

`//core/framework:framework` is a synchronous Rust library for thin agentic harnesses. It owns the
OpenAI-compatible streaming chat turn loop, exact context-window accounting, compile-time tool
plugins, and the shared JSON config-file schema, validation, path resolution, atomic `0600` write,
and TTY bootstrap. `//core/framework:framework_session` is the shared session runtime and presentation
library (native Rust session loop, theme, renderer, stats, line input, key
decoding, the raw-mode editor, and shutdown/signal handling) built over the
shared common config; hosts keep their own preflight, host-specific config
extensions, and command-line binaries.

The turn loop and all callbacks are blocking. One `Agent` owns one conversation and runs on one host
thread; an agent is neither `Send` nor safe to call concurrently. There is no async runtime.

## Standalone deliverables

Two standalone packages under this directory build and publish independently
of `framework` and `libharness`:

- `libmcp`: a C ABI MCP server runtime with a Rust core and a thin C ABI
  static archive covering the stateless Streamable HTTP `/mcp` endpoint,
  `GET /health`, tool bridge, mDNS advertisement, MCP Events engine, and
  replay callback; see `core/framework/libmcp/README.md`.
- `libmcp-opencode`: a reusable OpenCode plugin library for mDNS DNS-SD
  discovery and URL lifecycle; see `core/framework/libmcp-opencode/README.md`.

The `libmcp` runtime has no dependency on `framework` or `libharness`, and each
package publishes only the release archive members documented in its README.

## Modules and public surface

| Module | Role |
| --- | --- |
| `types` | `ChatMessage`, `AssistantMessage`, `ToolCall`, `ToolDefinition`, `ToolResult`, `UsageMetadata`, `TurnMetadata`, `TurnOutcome`, `ContextPruning` |
| `config` | `EndpointConfig`, `ModelOptions`, `TemplateOptions`, `AgentConfig`, `ToolChoice` |
| `config_file` | Shared JSON config schema (`CommonConfig`, defaults, field helpers), validation, XDG/HOME and override path resolution, atomic `0600` write, TTY bootstrap, stdin line reading, token redaction |
| `budget` | `ContextBudget`, `DEFAULT_SAFETY_MARGIN_TOKENS`, `DEFAULT_MAX_TOOL_OUTPUT_BYTES` |
| `error` | `AgentError`, `TransportKind`, `HttpStatusClass`, redaction helpers |
| `cancel` | Cloneable `CancellationToken` |
| `observer` / `policy` | Single-threaded `Observer` trait and `ToolPolicy` trait; `PendingToolCall`, `ToolDecision` |
| `tools` | Object-safe `Tool` trait, `ToolRegistry`, JSON argument helpers |
| `build_info` | Shared `BuildInfoTool` (`build_info`), validated `BuildInfo` input, and libharness build stamp |
| `history` / `context` | Authoritative `ConversationHistory`, `Turn`/`TurnStep`, `ContextManager`, `ContextError`, `RequestProjection` |
| `tokenizer` | Pinned tokenizers, `TokenCounter`, `TokenizerCounter`, `ConservativeCounter`, `TokenCounterConfig`, model-name inference |
| `prompt` | `PromptInput`, `PromptRenderer`, `PromptTokenCounter`, `ExactPromptCounter`, DeepSeek/MiniCPM renderers and option types |
| `wire` / `sse` | OpenAI request construction, `SseParser`, `StreamAssembler` |
| `transport` | libcurl/OpenSSL FFI `HttpClient`, `HttpRequest`, `HttpResponse`, `HttpClient::stream_chat` |
| `agent` | `Agent`, `AgentBuilder`, `TurnReport`, `DEFAULT_MAX_TOOL_ROUNDS`, `default_max_parallel_tools`, `validate_initial_context` |

Common items are re-exported at the crate root (`framework::...`). All modules except `parallel` are
public.

## Shared session UI

`//core/framework:framework_session` (`crate_name = "framework_session"`) exposes the
shared native Rust session runtime and terminal presentation modules:

| Module | Role |
| --- | --- |
| `theme` | `Color`, `StyleRole`, `Theme`, `ColorSettings`, `ColorProbe`, `#RRGGBB` parsing, xterm-256 quantization, `Theme::from_config` over shared `CommonConfig`, `Theme::from_settings` over explicit `ColorSettings`, `Theme::from_colors`, terminal color capability checks, and TTY detection |
| `render` | `PromptMode`, section-framed `Renderer` for prompt, thinking, agent response, tool call, tool result, error, stats, and notification-block output, plus `reverse_video` |
| `stats` | `SessionStats`, `TokenTotals`, `ToolAggregate`, assistant/tool step lines, context-pruning lines, and session summary formatting |
| `input` | `ReadOutcome`, `LineInput`, `MemoryInput`, `StdinInput` with TTY/secret reading, non-TTY polling, shutdown handling, and `decode_line` |
| `keys` | `KeyEvent`, `KeyDecoder`, escape/paste timeouts, bracketed-paste and Kitty protocol constants, bounded CSI/paste limits, and `normalize_newlines` |
| `editor` | Raw-mode multiline Vim-style `Editor`/`EditorCore` (Insert, Normal, Visual, Search), history, registers, undo/redo, prompt/layout rendering, terminal protocol enter/leave, screen clearing, `Tty`, `Terminal`, and terminal-state restore |
| `signal` | `Shutdown` graceful-then-forced state machine, two-stage `SIGINT`/`SIGTERM` handler installation and global signal tracking, `ShutdownState`, `ShutdownMonitor` cancellation-token propagation and stop/join, terminal restoration and exit `130` on forced shutdown, program-label shutdown notices, and restorable `SignalHandlerRestore` installation for process-owning hosts |
| `redaction` | `REDACTED` (`[REDACTED]`), `Redactor`, and `StreamRedactor`: automatic `apiToken` plus host-secret redaction, longest-first overlapping-secret matching, recursive JSON value redaction, and bounded streaming holdback for split deltas |
| `session` | `SessionRequest` (shared `CommonConfig`, `ToolRegistry`, policy, initial context, program label, optional one-shot prompt, `redaction_secrets`, optional `observer_tee`, optional `build_info`, optional `external_messages`), `ExternalMessageProvider`, `ObserverTee` and C ABI-compatible `EVENT_*` event types, `SessionOptions`, `AllowAllPolicy`, `run_session`, `run_session_process_io`, and `select_input`; creates the agent internally and owns the observer, renderer, stats, REPL/one-shot loops, prompt and editor selection, idle external-message polling, shutdown notices, and exit codes |

It depends on `//core/framework:framework` (agent runtime, transport, tokenizers, tools),
`//core/framework:framework_core` (shared `CommonConfig` and metadata types), `libc`, and
`serde_json`; it does not depend on `harness_cli` or libpython. Focused tests are
`//core/framework:theme_test`, `//core/framework:render_test`, `//core/framework:stats_test`,
`//core/framework:input_test`, `//core/framework:keys_test`, `//core/framework:editor_test`,
`//core/framework:vim_test`, `//core/framework:signal_test`, `//core/framework:redaction_test`,
and `//core/framework:session_test` (the last uses mock tools and loopback SSE servers).

### External synthetic messages

`SessionRequest::with_external_messages` installs a host `ExternalMessageProvider` with
`next_message() -> Result<Option<SyntheticEvent>, String>` and
`acknowledge(&mut self, message_id: &str) -> Result<(), String>`. A frame is a bounded
`SyntheticEvent` parsed from JSON with required non-empty `id` (at most 256 bytes), `source`
(at most 128), `kind` (at most 128), `text` (at most 32768), and object `metadata` (at most
16384 bytes); the whole frame is at most 65536 bytes, control characters are rejected in
identifier/source/kind fields, unknown fields fail, and errors are stable non-secret messages
prefixed `invalid external message frame: `.

The provider is connected to the interactive REPL through an
`ExternalNotificationSource` installed as the agent step-notification source.
One-shot sessions never install that source and never call `next_message`,
`acknowledge`, or wake binding. At the top of every agent loop iteration, before cancellation
checks, context projection, or the model request, the source drains all
currently pending provider frames into one oldest-first batch. A repeated
already-delivered-unacknowledged ID ends collection without duplicating it, and
a callback error stages the valid frames already read before returning a
redacted error. Every notification stays a distinct `SyntheticEvent`; each is
shown through the observer as a notification block and injected as its own
synthetic message before the next projection and model request.

`Agent::run_notification_turn` starts a notification-only turn whose first
pending synthetic message begins the turn and whose remaining batch messages
are injected into that same active turn. When a user line starts the turn,
notifications already pending are injected into that user turn's first model
step, so a pending user prompt and pending notifications share one request.
Batches are acknowledged only after the model step that first includes those
messages completes successfully. A failed step keeps the injected messages in
history without re-injecting them, continues polling, and acknowledges those
IDs on the next successful step that includes them; ordinary user-turn rollback
is unchanged when no injected notifications exist. Provider and acknowledgement
errors are redacted and end the session with exit code `1`.

The REPL idle path uses `LineInput::read_line_with_idle` at the existing
~100 ms editor and non-TTY waits. When a notification triggers an idle wake,
the whole pending batch is promoted through a notification-only turn. When a
non-TTY stdin line is already ready together with the wake descriptor, the line
is read first and its user turn includes the pending notifications in the
first model step. Injected line inputs without an idle wait include pending
notifications in the next user turn or process them before exiting on EOF.
Shutdown skips polling.

A provider can replace the 100 ms idle poll with an event-driven wait by implementing
`bind_wake(&mut self, wake_fd: libc::c_int) -> Result<bool, String>` and returning `Ok(true)`.
The session creates a nonblocking `WakePipe`, passes a duplicated write descriptor to the
provider (closed by the session on rejection or bind failure), and includes the read
descriptor in the editor and non-TTY stdin `poll` calls, which then wait with timeout `-1`
instead of 100 ms. The host wakes the wait by writing one byte to the descriptor; the C
option field is `libharness_session_options.external_message_wake`, receiving a `wake_fd`
argument, and it requires `external_message_next` and `external_message_ack`. Graceful
shutdown also writes to the descriptor once, and a wake checks cancellation before polling
the provider. Providers that return `Ok(false)` or do not implement `bind_wake` keep the
100 ms idle poll. A bind error is redacted and ends the session with exit code `1`.

`Agent::run_synthetic_turn` records the message as a distinct `TurnInput::Synthetic` turn with
`origin = "external"` and its source, kind, ID, and metadata. It renders into prompts as a
user-role synthetic-event block, not a normal user instruction:

`[synthetic_event origin="external" source="..." kind="..." id="..." metadata={...}]
<text>
[/synthetic_event]`

The session redacts configured secrets from the ID, source, kind, text, and metadata before
history or model exposure while acknowledgement still uses the original ID. Existing user,
assistant, and tool rendering is unchanged.

### Shared build-info tool

`framework::build_info` provides the built-in `build_info` tool
(`BUILD_INFO_TOOL_NAME = "build_info"`, description `Return build and configuration information for this harness.`).
It takes empty object parameters, returns non-object arguments as a tool error, reports
`parallel_safe() = true`, and returns a JSON object with `version`, `commit`, optional `configPath`,
nested `libharness: {"version", "commit"}` from libharness's generated build stamp, and any extra
key-value pairs verbatim.

`BuildInfo::parse_json` validates the downstream build-info input. When supplied, the JSON must be
an object with non-empty string `version` and `commit`; the reserved keys `configPath`, `libharness`,
`version`, and `commit` are rejected as extras, and any other key accepts any JSON value. Errors are
stable, non-secret, and never echo rejected values. `BuildInfo::with_config_path` sets the optional
config path on a validated input, and `BuildInfoTool::with_config_path` sets it even when no
build-info input is present (an empty path is omitted from output).

Call `SessionRequest::with_build_info` to register the shared tool during session setup. Setup fails
cleanly before any model request when the request registry already contains a tool named `build_info`.
The C ABI session runner always registers the reserved `build_info` tool, including sessions with no
`build_info_json`, and rejects a downstream `tools_json` entry named `build_info`. A `BuildInfoTool`
built without a build-info value returns only the nested `libharness` object (plus `configPath` when
configured).

### Session redaction and observer tee

The shared session runtime builds a `Redactor` from the model `apiToken` plus any host secrets
supplied through `SessionRequest::redaction_secrets` or `with_redaction_secret` /
`with_redaction_secrets`. Empty secrets are ignored. Longer secrets win over shorter overlapping
secrets. Every displayed text and reasoning fragment, tool name, tool argument, tool result,
stats block, notice, error line, and observer JSON payload is redacted with `[REDACTED]`.

Text and reasoning deltas use a `StreamRedactor`. It emits safe text as soon as possible and holds
back only a suffix that can be the start of a secret, bounded by the longest secret length minus one
byte. Held text is flushed at section, turn, and session end. A secret split across any number of
deltas never reaches rendered output or observer events.

`SessionRequest::with_observer_tee` installs an optional `ObserverTee` callback. It receives events
after redaction with the same event type values and payload fields as the C ABI observer contract:
`EVENT_TEXT` (`0`, `{"delta": ...}`), `EVENT_REASONING` (`1`, `{"delta": ...}`),
`EVENT_TOOL_CALL_STARTED` (`2`, `index`, `id`, `name`, `arguments`),
`EVENT_TOOL_CALL_FINISHED` (`3`, same fields plus `content` and `is_error`),
`EVENT_TURN_FINISHED` (`4`, turn metadata and usage fields), and `EVENT_CONTEXT_PRUNED` (`5`,
`omitted_turns` and `omitted_tokens`). Rendering never requires a host observer; the tee only
observes redacted events. Errors returned from session setup and written to stderr are redacted
the same way.

## Quick start

```rust
use framework::{
    Agent, AgentConfig, ContextBudget, EndpointConfig, ModelOptions, PendingToolCall, Tool,
    ToolDecision, ToolPolicy, ToolRegistry, ToolResult, malformed_arguments, require_object,
};
use serde_json::{Value, json};

struct EchoTool;

impl Tool for EchoTool {
    fn name(&self) -> &str {
        "echo"
    }

    fn description(&self) -> &str {
        "returns the provided text"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"]
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        let object = match require_object(self.name(), arguments) {
            Ok(object) => object,
            Err(result) => return result,
        };
        let Some(text) = object.get("text").and_then(Value::as_str) else {
            return malformed_arguments(self.name(), "text must be a string");
        };
        ToolResult::success(text)
    }
}

struct AllowAll;

impl ToolPolicy for AllowAll {
    fn decide(&mut self, _call: &PendingToolCall) -> ToolDecision {
        ToolDecision::Allow
    }
}

fn build_agent(base_url: &str) -> Agent {
    let mut registry = ToolRegistry::new();
    registry.register(EchoTool).expect("register echo");
    let endpoint = EndpointConfig::new(base_url, "api-token");
    let config = AgentConfig::new(endpoint, ModelOptions::new("deepseek-v4.1-flash"));
    let budget = ContextBudget::new(131_072, 8_192);
    Agent::builder(config, budget)
        .with_registry(registry)
        .with_policy(AllowAll)
        .build()
        .expect("build agent")
}
```

Plugins are ordinary `rust_library` crates that implement `Tool` and expose an install function that
registers their tools. Host dependencies (state, clients, paths) are captured by value or `Arc` when
the plugin is constructed and injected into tools; there is no dynamic loading or link-time
auto-registration. `//core/framework/tests/example_plugin:example_plugin` is a `testonly` example of
this pattern.

## C ABI static library

`//core/framework:libharness` builds the static archive `libharness.a` from `src/c_api.rs` for C
callers; `core/framework/include/libharness.h` is the matching exported header.
`//core/framework:libharness_stripped` applies the pinned
`//third_party/llvm-strip:strip --strip-unneeded` action, removing debug sections and unneeded
symbols while preserving linkable global symbols; the release archive packages that stripped
archive, while `//core/framework:libharness` remains unstripped for local debugging. The
distributable release archive, static link flags, and asset naming are documented in
`core/framework/libharness/README.md`. The C ABI exposes
`libharness_agent_new`, `libharness_agent_run_turn`, `libharness_config_load`,
`libharness_config_resolve_path`, `libharness_build_info`, `libharness_agent_free`, and
`libharness_string_free` with opaque agent
handles and `extern "C"` callbacks for the tool executor, observer, and optional policy. It also
exposes `libharness_session_run` and the `libharness_session_options` / `libharness_session_io`
contracts for running the shared session runtime over caller-injected I/O.

- Creation options carry config JSON, tool definition JSON, the callbacks, opaque `user_data`, and
  an optional `initial_context` string. `config_json` uses the shared `CommonConfig` schema.
  `tools_json` is a JSON array of OpenAI-style `{"type": "function", "function": {...}}` definitions
  with unique names; a non-empty array requires a tool executor. `null` config, tools, or out
  pointers return structured error JSON when an error out pointer is supplied. `initial_context`
  must be valid UTF-8 when non-null; `null` or an empty string means no initial context.
- `initial_context` is sent on every model request as a separate user-role message after the system
  prompt and before conversation history. It is included in prompt-token accounting and is the first
  context dropped by pruning before any older conversation turn. It is never stored as a
  conversation/REPL user turn. Creation fails with structured non-secret error JSON when the initial
  context plus system prompt and tool definitions cannot fit the configured prompt budget.
- `libharness_config_load(app_dir, config_path, bootstrap, out_config_json, out_error_json)` loads,
  validates, and optionally bootstraps the shared `CommonConfig` through the same framework behavior
  as the Rust API. `app_dir` must be non-null and non-empty. A non-null `config_path` is the explicit
  override; `null` resolves `$XDG_CONFIG_HOME/<app_dir>/config.json` then
  `$HOME/.config/<app_dir>/config.json`. A non-zero `bootstrap` allows interactive TTY bootstrap
  (prompting for optional `apiToken` and `baseUrl`, validating before the atomic `0600` write); zero
  loads an existing file only. Missing files on non-TTY stdin fail without prompting or writing, and
  invalid configs fail without writing. Success returns the config JSON; failures return structured
  error JSON with status `LIBHARNESS_STATUS_CONFIG` or `LIBHARNESS_STATUS_INVALID_ARGUMENT` and no
  token values.
- `libharness_config_resolve_path(app_dir, config_path, out_path, out_error_json)` resolves the
  config file path with the same XDG/HOME rules as `libharness_config_load`: a non-null
  `config_path` is returned as the explicit override, otherwise `$XDG_CONFIG_HOME/<app_dir>/config.json`
  then `$HOME/.config/<app_dir>/config.json`. It performs no existence check and no canonicalization,
  writes the owned path string to `out_path` (released with `libharness_string_free`), and returns
  structured non-secret error JSON on invalid arguments or missing environment.
- `libharness_build_info()` returns an owned JSON string `{"version":"...","commit":"..."}` generated
  through `//rules:build_info.bzl`; unstamped builds report `0.0.0` and a 40-zero placeholder commit,
  and release stamping propagates the validated tag version and commit.
- A `null` policy allows every call, a `null` observer drops events, and `null` tool output or an
  error flag becomes a tool error result. Callback panics are contained: executor panics become tool
  error results, policy panics deny the call, and observer panics are ignored.
- Every returned string, including config JSON, build info, report and error JSON, is owned by the
  library and must be released with `libharness_string_free`; null is accepted by the free functions.
  Agent handles are released with `libharness_agent_free`. Callback-returned tool strings are copied
  before the callback returns. Error JSON never includes the configured `apiToken`.

### Session runner (`libharness_session_run`)

`libharness_session_run(options, out_exit_code, out_error_json)` runs the shared
`framework_session` runtime using the same strict common-config JSON parsing, colors, tool
registry, policy, and redaction as the Rust session API. `options` and `out_exit_code` must be
non-null and `out_exit_code` starts at `0`. A completed session returns `LIBHARNESS_STATUS_OK`
with the session exit code in `*out_exit_code` (`0` for normal completion or graceful shutdown,
`1` for write/input errors, `130` for forced shutdown) and no error JSON. Setup and validation
failures return a non-OK status with structured non-secret error JSON and leave the exit code at
`0`; failures are classified as `LIBHARNESS_STATUS_INVALID_ARGUMENT`, `LIBHARNESS_STATUS_CONFIG`,
or `LIBHARNESS_STATUS_RUNTIME`. Panics across the extern boundary are contained as
`LIBHARNESS_STATUS_PANIC`.

`libharness_session_options` carries:

- `config_json`: required strict shared config JSON including color fields and budget limits.
- `tools_json`: required JSON array of OpenAI-style tool definitions with unique names; a non-empty
  array requires `tool_executor`.
- `tool_executor`, `policy`, `observer_tee`: C callbacks matching the agent ABI. `null` policy
  allows every call, `null` observer tee drops events, and callback panics are contained (executor
  panics become tool errors, policy panics deny, observer panics are ignored).
- `user_data`: opaque pointer passed unchanged to all callbacks.
- `initial_context`: optional user-role context text (`null` or empty means none) validated
  against the configured prompt budget.
- `program_label`: required non-empty label used in shutdown notices and stderr prefixes;
  whitespace-only labels are rejected.
- `one_shot_prompt`: optional prompt string. `null` selects the line REPL; a present value must
  be non-empty and non-whitespace.
- `redaction_secrets_json`: optional JSON array of secret strings. Redaction covers `apiToken`,
  host secrets, rendered output, tool lines, stats, notices/errors, and observer tee payloads.
- `io`: optional `libharness_session_io`. When null, the runner uses process stdout/stderr/stdin,
  TTY raw-mode editing, terminal color checks, and process signal handlers. When non-null, the
  struct must provide `write_output` and, in REPL mode, `read_line`; optional `is_tty` and
  `clear_screen` callbacks default to non-TTY and no-op. Callback text/bytes remain borrowed until
  the next callback or session end. A non-zero write callback result reports an output error.
- `build_info_json`: optional JSON object used by the always-registered reserved `build_info` tool.
  `null` means no downstream build info; a non-null value must be valid JSON (an empty string is
  invalid). When provided, `version` and `commit` must be non-empty strings; `configPath` and `libharness` are
  reserved extra keys; other keys accept any JSON value and are emitted verbatim. Invalid JSON,
  non-objects, missing/empty `version`/`commit`, and reserved keys fail session setup with
  `LIBHARNESS_STATUS_INVALID_ARGUMENT` and stable non-secret errors that do not echo rejected values.
  Without it the tool returns only nested `libharness` (plus `configPath` when given). A `tools_json`
  entry named `build_info` fails session setup with `LIBHARNESS_STATUS_CONFIG`.
- `config_path`: optional config file path emitted as `configPath` when non-empty (`null` or empty
  is omitted). Only the path is reported; config file contents (including `apiToken`) are never
  included.
- `external_message_next` / `external_message_ack`: trailing optional callback pair for idle
  synthetic messages. Both must be null or both non-null; mismatch fails setup with
  `LIBHARNESS_STATUS_INVALID_ARGUMENT`. `next` returns a borrowed NUL-terminated UTF-8 JSON frame
  or null; `ack` returns `0` after a successful synthetic turn. See
  `core/framework/libharness/README.md` for the bounded frame shape, idle polling, acknowledgement,
  redaction, and error contract.

`libharness_session_io` callback contract:

- `read_line(user_data, out_text) -> status`: returns `LIBHARNESS_READ_LINE` with NUL-terminated
  UTF-8 line text in `*out_text`, `LIBHARNESS_READ_EOF`, `LIBHARNESS_READ_SHUTDOWN`, or
  `LIBHARNESS_READ_ERROR` with an optional UTF-8 error message. Null `out_text` or invalid UTF-8
  is reported as an input error. `shutdown` is coerced to a graceful shutdown outcome.
- `write_output(user_data, stream, bytes, length) -> status`: `stream` is
  `LIBHARNESS_STREAM_STDOUT` or `LIBHARNESS_STREAM_STDERR`; non-zero fails the capture with a
  write error.
- `is_tty(user_data) -> int`: non-zero enables TTY presentation; `clear_screen(user_data) -> int`
  is used for `/clear`-style screen clears. A null callback is non-TTY / no-op.

ATOMICITY: setup (config/tools/program label/prompt/secrets/theme/initial-context checks) happens
before the runtime starts; setup errors write no session output. When `io` is null, the runner
installs restorable process signal handlers around the session and restores the prior handlers
and tracked signal state when the call returns.

## Configuration and budgets

- `EndpointConfig::new(base_url, api_token)` leaves `extra_headers` empty and sets
  `connect_timeout_ms` (`DEFAULT_CONNECT_TIMEOUT_MS = 10_000`) and `read_timeout_ms`
  (`DEFAULT_READ_TIMEOUT_MS = 60_000`). `base_url` must be an absolute `http`/`https` URL with a
  host and no userinfo, contain no
  whitespace/control characters; `api_token` may be empty (no `Authorization` header is emitted)
  and non-empty tokens must not contain whitespace/control characters. `Debug` redacts the token
  and extra-header values and strips URL userinfo.
- `ModelOptions::new(model)` sets `stream = true` and `ToolChoice::Auto`; optional `temperature`,
  `top_p`, `max_tokens`, and `reasoning_effort` are emitted only when set. Validation rejects empty or
  padded model names, `stream = false`, non-finite/negative temperatures, `top_p` outside `0..=1`,
  zero `max_tokens`, empty reasoning effort, and empty `ToolChoice::Function` names.
- `TemplateOptions` holds `enable_thinking`, `drop_thinking`, `reasoning_effort`, and
  `add_generation_prompt` (default `true`). Exact accounting requires `add_generation_prompt = true`.
  `AgentConfig::new(endpoint, model)` defaults template options and empty `system_prompt` and
  `initial_context`; use `with_system_prompt` and `with_initial_context`. When both model and
  template set `reasoning_effort`, they must match.
- `config_file` owns the shared JSON config file surface: common fields `apiToken`, `baseUrl`,
  `model`, `systemPrompt`, `contextWindowTokens`, `reservedOutputTokens`, `safetyMarginTokens`,
  `maxToolOutputBytes`, `maxToolRounds`, `textColor`, `thinkingTextColor`, `toolCallColor`,
  `agentResponseColor`, and `notificationColor` with camelCase keys, strict unknown-field rejection
  through a host extension allowlist (`parse_config_object`), shared field parsers, and common
  endpoint/model/color/limit/budget validation helpers. Color fields accept case-insensitive
  `#RRGGBB` hex values and reject invalid input with the field name; defaults are `#ffffff`,
  `#b0b0b0`, `#ffffff`, `#ffffff`, and `#ffffff`. Defaults for the other fields match the harness
  schema (`minicpm5-2b`, `131072`, `8192`, `64`, `16384`, `16`). Parsing, serialization, bootstrap
  writes, and `CommonConfig::Debug` include all five color fields; `CommonConfig::Debug` redacts
  `apiToken` and validation errors never include token values.
- Path resolution is parameterized by application directory name: `config_path_from(app_dir, xdg,
  home)` uses `$XDG_CONFIG_HOME/<app>/config.json`, then `$HOME/.config/<app>/config.json`;
  `config_path_with_override_from`/`config_path_with_override` select an explicit `--config`-style
  override first and otherwise fall back to env-based XDG/HOME resolution. The C ABI
  `libharness_config_resolve_path` exposes that same resolution without an existence check or
  canonicalization. `resolve_config_path` canonicalizes an existing path.
- `write_atomic(path, bytes)` and `write_config_atomic(path, &config)` create parents, write a
  `0600` temp file, `sync_all`, and rename atomically, removing the temp file on failure. Bootstrap
  prompts `apiToken (optional): ` then `baseUrl: `, validates before writing, and leaves the
  filesystem untouched on validation, read, or prompt failures. `load_or_bootstrap_tty_with` refuses
  a missing config when `is_tty = false` without prompting or writing;
  `load_or_bootstrap_from_env` resolves the app path and uses real stdin TTY detection. The generic
  `load_or_bootstrap_with` keeps caller-injected prompt/read-line behavior for hosts that provide
  their own input handling (for example `harness_cli`'s piped-stdin bootstrap).
- `ContextBudget::new(context_window_tokens, reserved_output_tokens)` defaults
  `safety_margin_tokens = 64` and `max_tool_output_bytes = 16_384`; use
  `with_safety_margin_tokens` and `with_max_tool_output_bytes`. Validation requires nonzero window,
  reserved output, and tool-output cap, plus `context_window_tokens > reserved_output_tokens +
  safety_margin_tokens`. `available_prompt_tokens()` returns the usable prompt budget.

## Agent loop, history, and context accounting

`Agent::builder(config, budget)` validates the config, budget, headers, and builder settings eagerly.
A `ToolPolicy` is required (`with_policy`); the observer defaults to a no-op, the cancellation token
to a fresh one, `max_tool_rounds` to `DEFAULT_MAX_TOOL_ROUNDS` (16), and `max_parallel_tools` to
`default_max_parallel_tools()`. Optional builder methods are `with_registry`,
`with_token_counter`, `with_observer`, `with_cancellation_token`, `with_session_header` (overrides
the generated `x-opencode-session` header), and `with_max_tool_rounds`/`with_max_parallel_tools`
(both must be greater than zero). Every agent generates one random `ses_<32 hex>` session ID at
build time unless `with_session_header` overrides it, and sends it as `x-opencode-session` on every
model request so OpenCode Go/Console can route and cache the conversation.

`Agent::run_turn(user_content)` runs `request -> stream/assemble -> append assistant -> execute tools
-> repeat` until a response has no tool calls. For each model request it:

1. Projects context from authoritative history (`ContextManager::project_with_initial_context`) and
   emits `Observer::on_context_pruned`. A non-empty `AgentConfig::initial_context` is sent as a
   separate user-role message after the system prompt and before history, is counted in prompt
   tokens, and is the first context dropped when pruning is needed before any older turn. Creation
   rejects an initial context that cannot fit with the system prompt and tool definitions.
2. Builds `/chat/completions` JSON (system prompt, projected messages, registered tool definitions,
   `stream: true`, `stream_options.include_usage: true`, explicit model options) and headers
   (`Authorization: Bearer ...` only when `api_token` is non-empty, `Content-Type`, `User-Agent`,
   the generated or overridden session header, configured extra headers).
3. Streams SSE through `HttpClient::stream_chat`, forwarding text/reasoning deltas to the observer.
4. Records usage, rejects tool-call rounds beyond `max_tool_rounds` with `AgentError::Protocol`,
   appends the assistant message, emits `on_turn_finished`, and stops if there are no tool calls.
5. Consults `ToolPolicy` and executes each tool call, emitting `on_tool_call_started` and
   `on_tool_call_finished` and appending matched tool results in model order.

`TurnReport` returns the final `TurnOutcome`, per-turn `usage`, `model_requests`, `tool_rounds`,
`tool_calls_handled`, and the last `ContextPruning`. `run_turn` is atomic with respect to history: on
any error or cancellation it restores the pre-turn history snapshot. Cumulative session usage records
usage from model responses received during the turn (including responses received before a later
failure), while the completed-turn count increments only when `run_turn` returns `Ok`.

History rules:

- `ConversationHistory` stores turns of a user message plus ordered assistant/tool `TurnStep`s.
  `append_user` rejects a pending previous turn; `append_assistant` rejects empty/duplicate tool-call
  ids, pending tool results, and assistant messages after a terminal step; `append_tool_result`
  rejects unmatched calls and duplicate results.
- Tool output is capped on ingestion to `max_tool_output_bytes` using UTF-8-safe head+tail elision
  around `TOOL_OUTPUT_ELISION_MARKER` (`\n...<truncated>...\n`). The observer's finished callback sees
  the stored (capped) content.
- `ContextManager::project` is non-destructive. It always includes the system prompt, tool
  definitions, and the newest complete turn, then selects the longest contiguous suffix of complete
  turns that fits `available_prompt_tokens` using whole-prompt exact token counts. An assistant
  message with `tool_calls` and its results are never split. If the newest turn alone cannot fit, it
  returns `ContextError::MandatoryTurnOverflow`. `RequestProjection` reports the `PromptInput`, exact
  `prompt_tokens`, `available_prompt_tokens`, and `ContextPruning { omitted_turns, omitted_tokens }`
  where omitted tokens are the exact full-prompt minus projected-prompt difference.

`ContextError` maps to `AgentError::Context`.

## Tool contract and parsing

`Tool` is object-safe and `Send + Sync` with `name`, `description`, `parameters` (JSON schema),
`execute(&Value) -> ToolResult`, and `parallel_safe() -> bool` (default `false`).

- `ToolRegistry::register` rejects empty and duplicate names; `get`, `names`, `definitions`,
  `openai_tools`, `execute`, `execute_raw`, and `execute_sequential` cover lookup, serialization, and
  direct execution.
- Helpers `parse_arguments`, `require_object`, `malformed_arguments`, `empty_parameters`, and
  `tool_definition` implement the standard JSON-object argument boundary. Empty raw arguments parse
  as `{}`; non-object JSON or non-object parsed arguments return error results.
- The shared `build_info` tool is provided by `framework::build_info::BuildInfoTool` and registered by
  `SessionRequest::with_build_info` (and always by the C ABI session runner); see "Shared build-info
  tool".
- Unknown tools and malformed arguments become `ToolResult::error` values rather than aborting the
  turn. Denied calls become `tool call denied: <reason>` error results. Tool result errors are fed
  back to the model as `role: tool` messages in model order.
- `ConversationHistory::append_assistant` normalizes model tool-call arguments that are whitespace or
  invalid/non-object JSON to `{}` so later prompt projections stay renderable for both providers;
  valid object JSON and empty arguments are preserved unchanged. The MiniCPM prompt renderer keeps
  scalar parameters in Python `str` form and serializes array and object parameters as Python `tojson`
  JSON text (wrapping the value in CDATA when it contains `<`, `&`, or a newline), so nested object
  arguments such as Hue `state` payloads can be projected and token-counted.

## Tokenizers, templates, and model inference

Tokenizer selection normalizes the model name by trimming, lowercasing, taking the last non-empty
`/` or `:`-separated segment (trims it), and converting `_` to `-`.

Known aliases:

- DeepSeek-V4.1-Flash: `deepseek-v4.1-flash`, `deepseek-v4.1-flash-fast`, `deepseek-v4.1`,
  `deepseek-v4`.
- MiniCPM5-2B: `minicpm5-2b`, `minicpm-5-2b`, `minicpm5`, `minicpm-5`.
- Unknown model names use `ConservativeCounter`, whose `count_tokens` is the UTF-8 byte length; in the
  agent loop unknown models use a conservative `PromptTokenCounter` over the rendered wire JSON plus
  system prompt/tools. `TokenCounterConfig` and `AgentBuilder::with_token_counter` accept a custom
  `Arc<dyn TokenCounter>` override.

`infer_model_family` returns `Option<ModelFamily>`; `token_counter_for_model`,
`prompt_renderer_for_model`, and `exact_prompt_counter_for_model` use the same inference.
`prompt_renderer_for_family` and `exact_prompt_counter_for_family` are the family-level variants.

Both model families ship pinned assets:

- `third_party/tokenizers` downloads `tokenizer.json` and `chat_template.jinja` for
  `deepseek-ai/DeepSeek-V4.1-Flash` and `openbmb/MiniCPM5-2B` at explicit commits with SHA-256
  verification.
- `tools/asset_pack` compresses them deterministically with pinned `flate2` into `compile_data`
  embedded in the crate; they are lazily decompressed once per process via `OnceLock`
  (`deepseek_tokenizer`, `minicpm_tokenizer`, `deepseek_chat_template`, `minicpm_chat_template`).
- The `Tokenizer` engine is an in-repo HuggingFace-compatible byte-level BPE implementation (added
  token trie, sequential `Split`/`ByteLevel` pre-tokenizers with pinned `regex`, BPE ranks,
  post-processor BOS behavior). `encode(text, add_special_tokens)`, `decode`,
  `token_count(text, add_special_tokens)`, and `vocab_size` are public.
- Prompt renderers port the pinned Jinja templates directly to Rust and verify the template SHA-256
  on construction (`MiniCpmRenderer::new`, `DeepSeekRenderer::new`,
  `verify_minicpm_template`, `verify_deepseek_template`; constants
  `MINICPM_CHAT_TEMPLATE_SHA256` and `DEEPSEEK_CHAT_TEMPLATE_SHA256`). `ExactPromptCounter` renders a
  `PromptInput` and counts tokens with `add_special_tokens = false` so template-provided BOS is not
  duplicated.
- `TemplateOptions` are resolved per family: MiniCPM supports only `enable_thinking` and rejects
  `drop_thinking` and `reasoning_effort`; DeepSeek maps `enable_thinking = Some(false)` to chat mode
  and `None`/`Some(true)` to thinking mode, defaults `drop_thinking = true` (effective drop disabled
  when top-level tools are attached), and accepts `reasoning_effort` as `low` (50), `medium` (62),
  `high` (75), `max` (100), or decimal `1..=100` with default 75. Unsupported combinations and
  malformed message shapes return typed `PromptError` values.

## Observer, policy, cancellation, and errors

`Observer` callbacks all have no-op defaults and run only on the agent thread:
`on_text_delta`, `on_reasoning_delta`, `on_tool_call_started(&PendingToolCall)`,
`on_tool_call_finished(&PendingToolCall, &ToolResult)`, `on_turn_finished(&TurnMetadata)`, and
`on_context_pruned(&ContextPruning)`. Pruning is reported before every request, turn-finished after
each model response is appended, and started/finished pair for every call including denied calls.

`ToolPolicy::decide(&PendingToolCall) -> ToolDecision` returns `ToolDecision::Allow` or
`ToolDecision::Deny { reason }` (`ToolDecision::deny` helper). Policy calls occur in model order on
the agent thread; a denial still produces a started/finished observer pair and an error tool result.

`CancellationToken` is a cloneable `Arc<AtomicBool>` with `cancel()` and `is_cancelled()`. Cancellation
is checked before a turn, before and after model streaming, around policy decisions and tool-start
callbacks, between tool calls, and between curl multi poll iterations. Streaming transport runs a
`curl_multi_poll` loop with a 50 ms poll interval, checking cancellation and the activity/read
timeout between polls so a stalled transfer returns `AgentError::Cancelled` promptly while preserving
the existing callbacks and transfer error semantics. Cancellation is cooperative: running tools are
not forcibly killed, and the turn rolls history back before returning `AgentError::Cancelled`
(parallel workers are joined before returning).

`AgentError` variants: `Config`, `Transport { kind }`, `Http { status, class, retry_after,
retry_after_ms, log_id, body_excerpt }`, `Protocol`, `Context`, and `Cancelled`. Transport maps libcurl
failures to `TransportKind` (`Timeout`, `Reset`, `Connect`, `Dns`, `Tls`, `Aborted`, `Other`); HTTP
responses map non-2xx statuses to `Http` with `HttpStatusClass`, retry metadata, optional log id, and
a bounded redacted body excerpt (default `DEFAULT_BODY_EXCERPT_BYTES = 4096`). The framework performs
no automatic retries. Secrets (API tokens, header values, URL userinfo) are redacted from errors,
body excerpts, and `Debug` output. `wire` and `sse` expose request builders and the streaming parser
for hosts that need lower-level control; protocol/parse errors are `AgentError::Protocol`.

## Parallel tool dispatch

`Tool::parallel_safe` defaults to `false`, so tools opt in. When an assistant message contains at
least one call to a registered tool whose `parallel_safe()` is `true`, the agent:

- Pre-consults `ToolPolicy` and emits `on_tool_call_started` for every call in model order on the
  agent thread before any execution.
- Runs parallel-safe calls on `std::thread::scope` worker threads bounded by
  `min(jobs, max_parallel_tools)`; non-safe, denied, and unknown calls run serially on the agent
  thread.
- Delivers worker completions through a single channel drained on the agent thread for
  `on_tool_call_finished` and history appends, keeping observer callbacks single-threaded and history
  results in the model's original tool-call order.
- Converts panics in both serial and parallel tool execution into `<tool>: tool execution panicked`
  error results.
- Clones cancellation tokens to workers; workers stop fetching new jobs on cancellation or error,
  while in-flight tools are joined rather than killed.

Batches with no parallel-safe calls keep the sequential path. `AgentBuilder::with_max_parallel_tools`
rejects zero with `AgentError::Config`; `Agent::max_parallel_tools()` exposes the bound.

## Build, test, and verification

The crate is Bazel-only (bzlmod, Rust edition 2024), statically links pinned curl/openssl through
`:curl_native`, and depends on pinned `serde_json`, `regex`, and `flate2`. HTTPS requests verify
server certificates against `/etc/ssl/certs/ca-certificates.crt` or, when that file is absent,
`/etc/ssl/cert.pem` via libcurl `CURLOPT_CAINFO`. All tests are offline:
transport and agent tests use loopback `TcpListener` mock servers, tokenizer/template tests use
embedded assets and committed golden fixtures, and no host-tool shims or `WORKSPACE` file are used.

```sh
bazel build //core/framework/... //third_party/tokenizers/... //tools/asset_pack/...
bazel test //core/framework/...
bazel test //tools/lint/starlark:no_comments
bazel run //tools:verify
```

`bazel run //tools:verify` runs the repository-wide `bazel build //...` and
`bazel test //third_party/... //core/... //tools/...` gate and therefore needs the repository
prerequisites documented in the root `README.md`. Focused framework checks can be run with
`bazel test //core/framework:harness_integration_test --nocache_test_results`.
