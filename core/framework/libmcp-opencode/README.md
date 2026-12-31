# libmcp-opencode

`libmcp-opencode` is a reusable TypeScript library for discovering MCP servers
through mDNS DNS-SD and for maintaining a discovered server URL over time. It
contains no default plugin side effects and no application service identity,
TXT policy, or URL policy. Callers supply the service type, instance name,
expected TXT entries, the query transport policy, and any URL building.

## DNS-SD resolver

`resolveMdnsService(options)` queries PTR, SRV, TXT, and A records through a
`node:dgram` UDP socket and returns a parsed service, or `null` when discovery
does not complete within its bounded attempts:

```ts
import { resolveMdnsService } from "libmcp-opencode";

const service = await resolveMdnsService({
  serviceType: "_example-mcp._tcp.local.",
  instanceName: "Example MCP",
  expectedTxt: { role: "primary" },
  timeoutMs: 1000,
});
```

The resolved `MdnsService` contains the normalized `serviceType`,
`instanceName`, `instanceFullName`, `hostname`, `port`, unique IPv4
`addresses`, and parsed TXT `txt` map plus raw `txtEntries`. Matching compares
record owner names and PTR targets case-insensitively while ignoring a single
trailing dot. Invalid or truncated DNS packets are rejected, and a malformed
response is ignored while the lookup continues until a valid response or the
bounded timeout.

Required options are `serviceType` and `instanceName`. Optional options are:

- `expectedTxt`: object of required TXT key/value pairs; defaults to `{}`.
  Every expected key must exist with the exact value.
- `timeoutMs`: per-attempt lookup timeout in milliseconds; bounded.
- `attempts`: bounded query attempts per record stage.
- `retryDelayMs`: bounded delay between attempts.
- `queryPolicy`: injectable mDNS transport policy; defaults to
  `DEFAULT_MDNS_QUERY_POLICY` with multicast address `224.0.0.251`, port
  `5353`, interface address `127.0.0.1`, and bind address `0.0.0.0`. Omit
  `interfaceAddress` to skip selecting a multicast interface.
- `scheduler`: timer seam for deterministic tests; defaults to global timers.
- `signal`: abort signal that cancels the lookup and closes the socket.
- `createSocket`: socket factory seam; defaults to a `node:dgram` UDP4 socket.

The DNS codec helpers `encodeQuery`, `parseDnsMessage`, and `parseTxtEntries`
are exported for callers and tests that need packet-level control.

## Discovery lifecycle

`ServiceDiscovery` retries until the first match, refreshes periodically,
reports URL changes, and cleans up its own timer and in-flight lookup when
stopped:

```ts
import { ServiceDiscovery } from "libmcp-opencode";

const discovery = new ServiceDiscovery({
  resolve: async (signal) => {
    const service = await resolveMdnsService({
      serviceType: "_example-mcp._tcp.local.",
      instanceName: "Example MCP",
      expectedTxt: { role: "primary" },
      signal,
    });
    return service ? `http://${service.addresses[0]}:${service.port}/mcp` : null;
  },
  onChange: async (url) => {
    // apply the new URL or clear the registration when url is null
  },
});

discovery.start();
```

Options are `resolve(signal)`, `onChange(url)`, optional `retryIntervalMs`
(default `2000`), optional `refreshIntervalMs` (default `30000`), and optional
`scheduler`. `start()` is idempotent while running. `stop()` is idempotent: it
increments a generation guard, clears the scheduled timer, and aborts any
in-flight resolution so stale results cannot update the URL or schedule work.
A failed `resolve` is treated as unavailable; a failed `onChange` leaves the
current URL unchanged and retries at the retry interval. `discovery.url`
exposes the last successfully reported URL.

## OpenCode plugin factory

`createMcpDiscoveryPlugin(options)` builds a reusable OpenCode plugin that
discovers one remote MCP server, registers it through `ctx.mcp.transform`, and
keeps the registration current. The module entrypoint has no default export and
performs no side effects on import; work begins only when `setup(ctx)` runs.

Required options are `serverName` (also the returned plugin `id`),
`serviceType`, `instanceName`, and `buildUrl(service)`. `buildUrl` receives the
resolved service and owns address and path policy. Optional options are:

- `expectedTxt`: required TXT key/value pairs; defaults to `{}`.
- `lookupTimeoutMs`: per-lookup timeout; defaults to `1000`.
- `retryIntervalMs`: retry interval while the service is unavailable; defaults
  to `2000`.
- `refreshIntervalMs`: re-resolution interval after discovery; defaults to
  `30000`.
- `scheduler`: timer seam for deterministic tests.
- `resolveService`: resolver seam for deterministic tests; defaults to
  `resolveMdnsService`.

```ts
import { createMcpDiscoveryPlugin } from "libmcp-opencode";

const plugin = createMcpDiscoveryPlugin({
  serverName: "example",
  serviceType: "_example-mcp._tcp.local.",
  instanceName: "Example MCP",
  expectedTxt: { path: "/mcp" },
  buildUrl: (service) =>
    `http://${service.addresses[0]}:${service.port}/mcp`,
});

export default {
  id: "example",
  async setup(ctx) {
    return plugin.setup(ctx);
  },
};
```

`setup(ctx)` registers the transform immediately with the current URL, which
starts empty, then starts discovery. Discovery retries until the service is
found and re-resolves periodically. When the built URL changes, the plugin
updates the transform input and calls `ctx.mcp.reload()`; when the URL becomes
unavailable, it removes the server registration and calls reload. If reload
fails, the previous URL is kept and discovery retries. The cleanup function
returned by `setup` stops timers, aborts an in-flight lookup, and disposes the
transform registration; repeated cleanup is a no-op and another setup has its
own independent state. The library contains no application service identity,
Hue constants, or session and automation behavior.

## Bundle and release archive

The Bazel target `//core/framework/libmcp-opencode:libmcp_opencode` bundles the
entrypoint into `libmcp-opencode.js` with the pinned Bun binary through the
existing `opencode_bundle` rule, targeting Node ESM with `node:dgram` kept
external. The bundle exports `createMcpDiscoveryPlugin`, the discovery helpers
and constants, and has no default export.

The root target `//:libmcp_opencode` is a `pkg_tar` with
`package_file_name = "libmcp-opencode.tar.gz"` containing only
`libmcp-opencode.js` and `BUILD-INFO.txt`; it does not contain a README.
Release publication produces `libmcp-opencode-vX.Y.Z.tar.gz` in
`$HOME/Downloads` alongside the libharness and libmcp archives.

## Verification

```sh
bazel build //core/framework/libmcp-opencode/... //:libmcp_opencode --jobs=1
bazel test //core/framework/libmcp-opencode:bun_test //core/framework/libmcp-opencode:bundle_test //tools/libmcp_archive:opencode_archive_test --jobs=1 --nocache_test_results --test_output=errors
```

Tests use fake UDP sockets and fake timers, so they do not depend on real
network access or wall-clock time.
