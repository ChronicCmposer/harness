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

## Verification

```sh
bazel build //core/framework/libmcp-opencode/... --jobs=1
bazel test //core/framework/libmcp-opencode:bun_test --jobs=1 --nocache_test_results --test_output=errors
```

Tests use fake UDP sockets and fake timers, so they do not depend on real
network access or wall-clock time.
