# libmcp

`libmcp` is a standalone C ABI MCP server runtime for Harness hosts. It exposes
MCP tools over stateless Streamable HTTP at `/mcp` and a readiness endpoint at
`GET /health`. It does not depend on `framework`, `libharness`, or any host
application code; hosts provide tool definitions, a tool executor callback, and
optional event configuration through JSON strings.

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
  bounded event record while the server is running. Event delivery is currently
  a validation stub.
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
Strings are copied during `libmcp_server_new`.

- `bind_address`: IP address text; null or empty selects `127.0.0.1`.
- `port`: TCP port; zero selects an ephemeral port, reported by `start` and the
  port accessor.
- `tools_json`: required OpenAI-style function tool array; `"[]"` is valid.
- `tool_executor`: required when `tools_json` is non-empty.
- `events_json`: optional event definition array.
- `event_replay`: optional host replay callback.
- `mdns_*`: host-supplied service type, instance name, host name, and TXT JSON;
  a null or empty service type disables mDNS.
- `user_data`: passed to executor and replay callbacks.
- `max_concurrent_tool_calls`: zero selects one concurrent callback.
- `shutdown_timeout_ms`: zero selects a bounded default drain timeout.
- `max_request_body_bytes`: zero selects a bounded default request body limit.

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

Hermetic tests use an advertiser seam and need no network. An opt-in live
advertisement check runs when `LIBMCP_LIVE_MDNS=1` is set in the test
environment.

## Verification

Build and test this package with:

```sh
bazel build //core/framework/libmcp/... --jobs=1
bazel test //core/framework/libmcp:libmcp_test --jobs=1 --nocache_test_results --test_output=errors
```
