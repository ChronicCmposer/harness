import assert from "node:assert/strict";
import { test } from "bun:test";

import * as library from "./index.ts";
import {
  DEFAULT_LOOKUP_TIMEOUT_MS,
  DEFAULT_REFRESH_INTERVAL_MS,
  DEFAULT_RETRY_INTERVAL_MS,
  MCP_PROTOCOL,
  createMcpDiscoveryPlugin,
  type McpDiscoveryPluginOptions,
  type MdnsService,
  type ResolveMdnsServiceOptions,
} from "./index.ts";
import {
  FakeMcpContext,
  FakeScheduler,
  flushAsync,
} from "./test_support.ts";

const SERVICE_TYPE = "_libmcp-test._tcp.local.";
const INSTANCE_NAME = "Test MCP";

function fakeService(port: number): MdnsService {
  return {
    serviceType: SERVICE_TYPE,
    instanceName: INSTANCE_NAME,
    instanceFullName: `${INSTANCE_NAME}.${SERVICE_TYPE}`,
    hostname: "test-host.local",
    port,
    addresses: ["127.0.0.1"],
    txt: { path: "/mcp" },
    txtEntries: ["path=/mcp"],
  };
}

function buildUrl(service: MdnsService): string {
  return `http://${service.addresses[0]}:${service.port}/mcp`;
}

function baseOptions(
  overrides: Partial<McpDiscoveryPluginOptions> = {},
): McpDiscoveryPluginOptions {
  return {
    serverName: "example",
    serviceType: SERVICE_TYPE,
    instanceName: INSTANCE_NAME,
    buildUrl,
    ...overrides,
  };
}

test("registers the server immediately and uses settled lookup and interval defaults", async () => {
  const scheduler = new FakeScheduler();
  const context = new FakeMcpContext();
  const resolveCalls: ResolveMdnsServiceOptions[] = [];
  const answers: Array<MdnsService | null> = [null, fakeService(4101)];
  const built: MdnsService[] = [];
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      scheduler,
      resolveService: async (options) => {
        resolveCalls.push(options);
        return answers.shift() ?? null;
      },
      buildUrl: (service) => {
        built.push(service);
        return buildUrl(service);
      },
    }),
  );

  assert.equal(plugin.id, "example");
  const cleanup = await plugin.setup(context);
  assert.equal(context.mcp.transformCalls, 1);
  assert.equal(context.mcp.reloadCalls, 0);
  assert.equal(context.mcp.editor.servers.size, 0);

  await flushAsync();
  assert.equal(resolveCalls.length, 1);
  assert.equal(resolveCalls[0].serviceType, SERVICE_TYPE);
  assert.equal(resolveCalls[0].instanceName, INSTANCE_NAME);
  assert.deepEqual(resolveCalls[0].expectedTxt, {});
  assert.equal(resolveCalls[0].timeoutMs, DEFAULT_LOOKUP_TIMEOUT_MS);
  assert.equal(DEFAULT_LOOKUP_TIMEOUT_MS, 1000);
  assert.ok(resolveCalls[0].signal);
  assert.equal(scheduler.tasks.length, 1);
  assert.equal(scheduler.tasks[0].delayMs, DEFAULT_RETRY_INTERVAL_MS);
  assert.equal(DEFAULT_RETRY_INTERVAL_MS, 2000);
  assert.equal(built.length, 0);

  await scheduler.runNext();
  assert.equal(resolveCalls.length, 2);
  assert.equal(built.length, 1);
  assert.deepEqual(built[0], fakeService(4101));
  assert.equal(context.mcp.reloadCalls, 1);
  assert.deepEqual(context.mcp.editor.get("example"), {
    type: "remote",
    url: "http://127.0.0.1:4101/mcp",
    protocol: MCP_PROTOCOL,
  });
  assert.equal(MCP_PROTOCOL, "2026-07-28");
  assert.equal(scheduler.tasks.length, 1);
  assert.equal(scheduler.tasks[0].delayMs, DEFAULT_REFRESH_INTERVAL_MS);
  assert.equal(DEFAULT_REFRESH_INTERVAL_MS, 30000);
  await cleanup();
});

test("reloads only when the discovered URL changes and removes the server when unavailable", async () => {
  const scheduler = new FakeScheduler();
  const context = new FakeMcpContext();
  const answers: Array<MdnsService | null> = [
    fakeService(5101),
    fakeService(5101),
    fakeService(5202),
    null,
  ];
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      serverName: "changing",
      scheduler,
      resolveService: async () => answers.shift() ?? null,
    }),
  );
  const cleanup = await plugin.setup(context);
  await flushAsync();
  assert.equal(context.mcp.reloadCalls, 1);
  assert.deepEqual(context.mcp.editor.get("changing"), {
    type: "remote",
    url: "http://127.0.0.1:5101/mcp",
    protocol: MCP_PROTOCOL,
  });

  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 1);
  assert.deepEqual(context.mcp.editor.get("changing"), {
    type: "remote",
    url: "http://127.0.0.1:5101/mcp",
    protocol: MCP_PROTOCOL,
  });

  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 2);
  assert.deepEqual(context.mcp.editor.get("changing"), {
    type: "remote",
    url: "http://127.0.0.1:5202/mcp",
    protocol: MCP_PROTOCOL,
  });

  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 3);
  assert.equal(context.mcp.editor.get("changing"), undefined);
  assert.equal(scheduler.tasks[0].delayMs, DEFAULT_RETRY_INTERVAL_MS);
  await cleanup();
});

test("retries at the configured interval until found and refreshes at the configured interval", async () => {
  const scheduler = new FakeScheduler();
  const context = new FakeMcpContext();
  const answers: Array<MdnsService | null> = [
    null,
    null,
    fakeService(6101),
    fakeService(6101),
  ];
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      retryIntervalMs: 25,
      refreshIntervalMs: 250,
      lookupTimeoutMs: 50,
      expectedTxt: { path: "/mcp" },
      scheduler,
      resolveService: async (options) => {
        assert.equal(options.timeoutMs, 50);
        assert.deepEqual(options.expectedTxt, { path: "/mcp" });
        return answers.shift() ?? null;
      },
    }),
  );
  const cleanup = await plugin.setup(context);
  await flushAsync();
  assert.equal(scheduler.tasks[0].delayMs, 25);
  assert.equal(context.mcp.reloadCalls, 0);

  await scheduler.runNext();
  assert.equal(scheduler.tasks[0].delayMs, 25);
  assert.equal(context.mcp.reloadCalls, 0);

  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 1);
  assert.equal(scheduler.tasks[0].delayMs, 250);

  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 1);
  assert.equal(scheduler.tasks[0].delayMs, 250);
  await cleanup();
});

test("cleanup aborts in-flight discovery, clears timers, and disposes registrations", async () => {
  const scheduler = new FakeScheduler();
  const context = new FakeMcpContext();
  let capturedSignal: AbortSignal | undefined;
  let resolveInFlight: ((service: MdnsService | null) => void) | undefined;
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      retryIntervalMs: 100,
      refreshIntervalMs: 300,
      scheduler,
      resolveService: (options) => {
        capturedSignal = options.signal;
        return new Promise((resolve) => {
          resolveInFlight = resolve;
        });
      },
    }),
  );
  const cleanup = await plugin.setup(context);
  await flushAsync();
  assert.ok(capturedSignal);
  assert.equal(capturedSignal?.aborted, false);

  await cleanup();
  assert.equal(capturedSignal?.aborted, true);
  assert.equal(context.mcp.disposeCalls, 1);
  assert.equal(scheduler.tasks.length, 0);

  resolveInFlight?.(fakeService(7101));
  await flushAsync();
  assert.equal(context.mcp.reloadCalls, 0);
  assert.equal(context.mcp.editor.servers.size, 0);
  assert.equal(scheduler.tasks.length, 0);

  await cleanup();
  assert.equal(context.mcp.disposeCalls, 1);

  const scheduledScheduler = new FakeScheduler();
  const scheduledContext = new FakeMcpContext();
  const scheduledPlugin = createMcpDiscoveryPlugin(
    baseOptions({
      serverName: "scheduled",
      scheduler: scheduledScheduler,
      resolveService: async () => fakeService(7102),
    }),
  );
  const scheduledCleanup = await scheduledPlugin.setup(scheduledContext);
  await flushAsync();
  assert.equal(scheduledScheduler.tasks.length, 1);
  await scheduledCleanup();
  assert.equal(scheduledScheduler.tasks.length, 0);
  assert.equal(scheduledContext.mcp.disposeCalls, 1);
});

test("multiple setups keep their timers and registrations scope-owned", async () => {
  const scheduler = new FakeScheduler();
  const first = new FakeMcpContext();
  const second = new FakeMcpContext();
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      scheduler,
      resolveService: async () => null,
    }),
  );
  const firstCleanup = await plugin.setup(first);
  const secondCleanup = await plugin.setup(second);
  await flushAsync();
  assert.equal(scheduler.tasks.length, 2);

  await firstCleanup();
  assert.equal(first.mcp.disposeCalls, 1);
  assert.equal(second.mcp.disposeCalls, 0);
  assert.equal(scheduler.tasks.length, 1);

  await secondCleanup();
  assert.equal(second.mcp.disposeCalls, 1);
  assert.equal(scheduler.tasks.length, 0);
});

test("reload failures keep the previous URL and retry discovery", async () => {
  const scheduler = new FakeScheduler();
  const context = new FakeMcpContext();
  const answers = [
    fakeService(8101),
    fakeService(8101),
    fakeService(8202),
    fakeService(8202),
  ];
  context.mcp.reloadError = new Error("reload failed");
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      scheduler,
      resolveService: async () => answers.shift() ?? null,
    }),
  );
  const cleanup = await plugin.setup(context);
  await flushAsync();
  assert.equal(context.mcp.reloadCalls, 1);
  assert.equal(context.mcp.editor.servers.size, 0);
  assert.equal(scheduler.tasks[0].delayMs, DEFAULT_RETRY_INTERVAL_MS);

  context.mcp.reloadError = undefined;
  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 2);
  assert.deepEqual(context.mcp.editor.get("example"), {
    type: "remote",
    url: "http://127.0.0.1:8101/mcp",
    protocol: MCP_PROTOCOL,
  });

  context.mcp.reloadError = new Error("reload failed");
  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 3);
  assert.deepEqual(context.mcp.editor.get("example"), {
    type: "remote",
    url: "http://127.0.0.1:8101/mcp",
    protocol: MCP_PROTOCOL,
  });
  assert.equal(scheduler.tasks[0].delayMs, DEFAULT_RETRY_INTERVAL_MS);

  context.mcp.reloadError = undefined;
  await scheduler.runNext();
  assert.equal(context.mcp.reloadCalls, 4);
  assert.deepEqual(context.mcp.editor.get("example"), {
    type: "remote",
    url: "http://127.0.0.1:8202/mcp",
    protocol: MCP_PROTOCOL,
  });
  await cleanup();
});

test("option validation rejects malformed options and snapshots expectedTxt", async () => {
  assert.throws(() => createMcpDiscoveryPlugin(null as never));
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ serverName: "" })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ serviceType: "" })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ instanceName: "" })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(
      baseOptions({ buildUrl: null as unknown as (service: MdnsService) => string }),
    ),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(
      baseOptions({ resolveService: null as unknown as () => Promise<null> }),
    ),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(
      baseOptions({ expectedTxt: [] as unknown as Record<string, string> }),
    ),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ expectedTxt: { path: 1 as never } })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ expectedTxt: { "a=b": "c" } })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ expectedTxt: { path: "\u0000" } })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ lookupTimeoutMs: 0 })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ lookupTimeoutMs: 60001 })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ lookupTimeoutMs: 1.5 })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ retryIntervalMs: 0 })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(baseOptions({ refreshIntervalMs: -1 })),
  );
  assert.throws(() =>
    createMcpDiscoveryPlugin(
      baseOptions({ scheduler: null as unknown as FakeScheduler }),
    ),
  );

  const scheduler = new FakeScheduler();
  const context = new FakeMcpContext();
  const expectedTxt: Record<string, string> = { path: "/mcp" };
  const seen: Array<Record<string, string>> = [];
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      expectedTxt,
      scheduler,
      resolveService: async (options) => {
        seen.push(options.expectedTxt ?? {});
        return null;
      },
    }),
  );
  expectedTxt.path = "/changed";
  const cleanup = await plugin.setup(context);
  await flushAsync();
  assert.deepEqual(seen, [{ path: "/mcp" }]);
  await cleanup();
});

test("the library has no default plugin export and creation has no side effects", () => {
  assert.equal(Object.hasOwn(library, "default"), false);
  assert.equal(typeof library.createMcpDiscoveryPlugin, "function");
  assert.equal(typeof library.resolveMdnsService, "function");
  assert.equal(typeof library.ServiceDiscovery, "function");
  let resolveCalls = 0;
  let buildUrlCalls = 0;
  const scheduler = new FakeScheduler();
  const plugin = createMcpDiscoveryPlugin(
    baseOptions({
      scheduler,
      resolveService: async () => {
        resolveCalls += 1;
        return null;
      },
      buildUrl: (service) => {
        buildUrlCalls += 1;
        return buildUrl(service);
      },
    }),
  );
  assert.equal(plugin.id, "example");
  assert.equal(resolveCalls, 0);
  assert.equal(buildUrlCalls, 0);
  assert.equal(scheduler.tasks.length, 0);
});
