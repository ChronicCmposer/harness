# libmcp

`libmcp` is a standalone C ABI MCP server runtime for Harness hosts. It exposes
MCP tools over stateless Streamable HTTP at `/mcp` and a readiness endpoint at
`GET /health`. It does not depend on `framework`, `libharness`, or any host
application code; hosts provide tool definitions, a tool executor callback, and
optional event configuration through JSON strings.

## Release archive

The release archive is built for `linux/aarch64` musl with the repository's
hermetic LLVM toolchain and contains only:

| Entry | Purpose |
| --- | --- |
| `lib/libmcp.a` | Static archive exporting the C ABI |
| `include/libmcp.h` | Matching C header |
| `BUILD-INFO.txt` | Stamped build provenance (`GIT_TAG` and `GIT_COMMIT`) |

The archive does not contain a README; this repository document is
documentation only. `lib/libmcp.a` is the stripped release archive:
`//core/framework/libmcp:libmcp_static` is passed through the pinned
`//third_party/llvm-strip:strip --strip-unneeded`, which removes debug sections
and unneeded symbols while preserving the global `libmcp_*` symbols and archive
indexes required by downstream static linking.
`//core/framework/libmcp:libmcp_static` remains available unstripped for local
debugging.

The Bazel output basename is `libmcp-linux-aarch64-musl.tar.gz`, built by
`//:libmcp_linux_aarch64_musl`. Release publication produces the versioned
asset name `libmcp-linux-aarch64-musl-vX.Y.Z.tar.gz` in `$HOME/Downloads`.
Unstamped builds report the placeholder tag and commit and must not be
published.

## C ABI

`include/libmcp.h` declares the public API:

- `libmcp_server_new(options, out_server, out_error_json)` validates options
  and creates an opaque `libmcp_server` handle without binding a listener.
- `libmcp_server_start(server, out_port, out_error_json)` binds the listener,
  starts the runtime, and returns the actual bound port.
- `libmcp_server_port(server, out_port, out_error_json)` returns the actual
  bound port while the server is running.
- `libmcp_server_stop(server, out_error_json)` stops accepting requests, drains
  in-flight work within the configured timeout, and reports a runtime error if
  the timeout expires.
- `libmcp_server_publish_event(server, record_json, out_error_json)` validates a
  bounded event record while the server is running and fans it out to matching
  live event streams. A server that is not running returns `RUNTIME`.
- `libmcp_server_free(server)` closes the server, waits for active host
  callbacks to leave, and releases the handle. It accepts null.
- `libmcp_string_free(text)` releases strings returned through `out_error_json`;
  it accepts null.

Statuses are `OK` (0), `INVALID_ARGUMENT` (1), `CONFIG` (2), `RUNTIME` (3), and
`PANIC` (4). Errors are structured JSON with the shape
`{"error":{"status":<int>,"code":"...","message":"..."}}`. Messages never
contain host secrets. Panics that cross the C ABI are contained and reported as
`PANIC`.

## Options

`libmcp_server_options` is a fixed C struct with no `struct_size` field.
Strings are copied during `libmcp_server_new`. Fields are only appended, so
hosts must recompile against the header shipped with the archive they link.

- `bind_address`: IP address text; null or empty selects `127.0.0.1`.
- `port`: TCP port; zero selects an ephemeral port, reported by `start` and the
  port accessor.
- `tools_json`: required OpenAI-style function tool array; `"[]"` is valid.
- `tool_executor`: required when `tools_json` is non-empty.
- `events_json`: optional event definition array.
- `event_replay`: optional host replay callback, `int (*)(void *user_data,
  const char *request_json, const char **out_result_json, const char
  **out_error_message)`.
- `mdns_*`: host-supplied service type, instance name, host name, and TXT JSON;
  a null or empty service type disables mDNS.
- `user_data`: passed to executor and replay callbacks.
- `max_concurrent_tool_calls`: zero selects one concurrent callback.
- `shutdown_timeout_ms`: zero selects a bounded default drain timeout.
- `max_request_body_bytes`: zero selects a bounded default request body limit.
- `instructions`: optional server guidance for connected clients, advertised
  verbatim as the MCP `instructions` field of the `initialize` result and the
  `server/discover` response. Null, empty, or whitespace-only advertises no
  instructions. Non-UTF-8 text returns `INVALID_ARGUMENT`.

Invalid pointers and malformed C strings return `INVALID_ARGUMENT`. Invalid tool,
event, and mDNS configuration returns `CONFIG`.

## Runtime and tool bridge

The server runs a Tokio multi-thread runtime, binds a loopback TCP listener,
serves HTTP/1 through Hyper, and mounts rmcp's stateless Streamable HTTP service
at `/mcp`. Request bodies are bounded before MCP dispatch. The `/health`
endpoint returns `200` with `{"status":"ok"}` once the listener is ready and
stops answering after shutdown begins. Non-MCP paths return `404`.

`tools_json` entries use the same OpenAI function shape accepted by Harness:
`{"type":"function","function":{"name","description","parameters"}}`. `libmcp`
converts each entry to an MCP tool definition with `name`, `description`, and
`inputSchema`.

Tool calls invoke `libmcp_tool_executor` on a blocking worker, limited by
`max_concurrent_tool_calls`. The executor receives the tool name, the arguments
object as JSON text, the full JSON-RPC `_meta` object as JSON text (or `{}`),
and an out-parameter for the tool error flag. A null or non-UTF-8 return value
becomes a tool error. Results become one MCP text content item with `isError`;
no `structuredContent` is emitted. Executor panics are contained and returned
as tool errors.

`libmcp_server_free` closes the callback gate, stops accepting new callbacks,
waits for active callbacks to leave, and only then releases the handle, so host
callbacks are never invoked after `free` returns.

## mDNS advertisement

When `mdns_service_type` is non-null and non-empty, `libmcp_server_new`
validates the service type, instance name, host name, and TXT JSON. Malformed
values return `CONFIG`. `libmcp` contains no application identity or secret
fields: the service record comes from the host options, and the TXT record
contains only the supplied entries.

`libmcp_server_start` binds the listener, marks it ready, and only then
registers the service with the actual bound address and port. A registration
failure stops the listener and returns a structured `RUNTIME` error.
`libmcp_server_stop` and `libmcp_server_free` unregister the service and shut
down the advertiser with bounded waits. A null or empty service type skips
advertisement.

Hermetic tests use an advertiser seam and need no network. The opt-in live
advertisement check is a manual check outside the default gate:

```sh
bazel test //core/framework/libmcp:libmcp_test --jobs=1 --nocache_test_results --test_output=errors --test_env=LIBMCP_LIVE_MDNS=1
```

## Events engine

`events_json` entries have `name`, `description`, `delivery`, `inputSchema`,
and optional `payloadSchema`. Names and descriptions are non-empty, bounded
strings; `inputSchema` is a required object; `payloadSchema` is an optional
object when present; delivery entries must be supported modes and default to
`["push"]`; duplicate names and unknown fields are rejected with `CONFIG`.

`libmcp_server_publish_event` accepts a bounded object with `eventId`, `name`,
`timestamp`, `data`, and optional `cursor`. Required fields are non-empty and
bounded, `data` is an object, unknown fields are rejected, `cursor` defaults to
`eventId`, and `name` must be registered. Invalid records return
`INVALID_ARGUMENT`.

The server advertises the `io.modelcontextprotocol/events` capability with the
registered event type names. `events/list` returns `resultType` `complete` and
the registered event definitions. `events/stream` accepts `name`, `arguments`,
optional `cursor`, and optional `maxAgeMs`. Subscription arguments match every
key and value at the top level of event `data` with JSON equality; an empty
arguments object matches all events of that name.

A stream starts with `notifications/events/active` carrying the active cursor,
`truncated`, `heartbeatMs`, and `_meta`. Live and replayed events use
`notifications/events/event` with `eventId`, `name`, `timestamp`, `data`,
`cursor`, and `_meta`. Heartbeats use `notifications/events/heartbeat` with the
last cursor and `_meta`. Stream notifications carry
`io.modelcontextprotocol/subscriptionId` equal to the request id.

Each stream has a bounded queue and a bounded subscriber count. Queue overflow
terminates the stream with `notifications/events/terminated` and an error. A
JSON-RPC `notifications/cancelled` request cancels the matching stream by typed
request key and returns `202`; client disconnect removes the subscription and
suppresses later delivery. Server shutdown cancels all active streams.

The optional `event_replay` callback receives a request object with `name`,
`arguments`, `cursor`, and `maxAgeMs`, and returns either a non-zero status with
an error message or a result object with `events` and `status`. The status
object requires `cursor`, `truncated`, and `hasMore`. `libmcp` copies borrowed
callback strings before returning, validates every returned record and status
field, requires the active cursor to match the last returned event, requires
`hasMore` to carry a cursor that advances, rejects duplicate event ids and
cursors across pages, and bounds pages and total replayed events. The host owns
storage, retention, deduplication, and ordering. Without a callback, replay is
empty and streams serve live events only.

## Static linking on musl Linux aarch64

The archive is built for the `aarch64-unknown-linux-musl` target and bundles
its Rust and native dependencies. Link it with an aarch64 musl C/C++ toolchain,
placing the archive after your own object files:

```sh
aarch64-linux-musl-gcc -static -Iinclude app.c -Llib -lmcp -lpthread -lm -o app
```

Clang/LLD users can target the same platform directly:

```sh
clang --target=aarch64-unknown-linux-musl --sysroot=<musl-sysroot> -static \
  -Iinclude app.c -Llib -lmcp -lpthread -lm -o app
```

If a linker requires the archive path explicitly, pass `lib/libmcp.a` in the
same position as `-Llib -lmcp`. Include `libmcp.h` with `-Iinclude`, and link
with a static musl runtime for a static aarch64 binary.

## Verification

Build and test this package with:

```sh
bazel build //core/framework/libmcp/... //:libmcp_linux_aarch64_musl --jobs=1
bazel test //core/framework/libmcp:libmcp_test //tools/libmcp_archive:archive_test --jobs=1 --nocache_test_results --test_output=errors
```
