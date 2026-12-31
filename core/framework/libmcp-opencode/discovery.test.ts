import assert from "node:assert/strict";
import { test } from "bun:test";

import {
  DEFAULT_REFRESH_INTERVAL_MS,
  DEFAULT_RETRY_INTERVAL_MS,
  ServiceDiscovery,
} from "./index.ts";
import { FakeScheduler, flushAsync } from "./test_support.ts";

test("retries until found then re-resolves periodically and reports URL changes only", async () => {
  const scheduler = new FakeScheduler();
  const answers: Array<string | null> = [
    null,
    null,
    "http://127.0.0.1:1001/mcp",
    "http://127.0.0.1:1001/mcp",
    "http://127.0.0.1:2002/mcp",
    null,
  ];
  const changes: Array<string | null> = [];
  let calls = 0;
  const discovery = new ServiceDiscovery({
    resolve: async () => {
      const answer = answers[calls] ?? null;
      calls += 1;
      return answer;
    },
    onChange: (url) => {
      changes.push(url);
    },
    retryIntervalMs: 5_000,
    refreshIntervalMs: 30_000,
    scheduler,
  });

  discovery.start();
  discovery.start();
  await flushAsync();

  assert.equal(calls, 1);
  assert.deepEqual(changes, []);
  assert.equal(discovery.url, null);
  assert.equal(scheduler.tasks.length, 1);
  assert.equal(scheduler.tasks[0].delayMs, 5_000);

  await scheduler.runNext();
  assert.equal(calls, 2);
  assert.deepEqual(changes, []);
  assert.equal(scheduler.tasks[0].delayMs, 5_000);

  await scheduler.runNext();
  assert.equal(calls, 3);
  assert.deepEqual(changes, ["http://127.0.0.1:1001/mcp"]);
  assert.equal(discovery.url, "http://127.0.0.1:1001/mcp");
  assert.equal(scheduler.tasks[0].delayMs, 30_000);

  await scheduler.runNext();
  assert.equal(calls, 4);
  assert.deepEqual(changes, ["http://127.0.0.1:1001/mcp"]);
  assert.equal(scheduler.tasks[0].delayMs, 30_000);

  await scheduler.runNext();
  assert.equal(calls, 5);
  assert.deepEqual(changes, [
    "http://127.0.0.1:1001/mcp",
    "http://127.0.0.1:2002/mcp",
  ]);
  assert.equal(discovery.url, "http://127.0.0.1:2002/mcp");
  assert.equal(scheduler.tasks[0].delayMs, 30_000);

  await scheduler.runNext();
  assert.equal(calls, 6);
  assert.deepEqual(changes, [
    "http://127.0.0.1:1001/mcp",
    "http://127.0.0.1:2002/mcp",
    null,
  ]);
  assert.equal(discovery.url, null);
  assert.equal(scheduler.tasks[0].delayMs, 5_000);
});

test("resolver failures are treated as unavailable and retried", async () => {
  const scheduler = new FakeScheduler();
  const changes: Array<string | null> = [];
  let calls = 0;
  const discovery = new ServiceDiscovery({
    resolve: async () => {
      calls += 1;
      if (calls === 1) throw new Error("socket failure");
      return "http://127.0.0.1:3003/mcp";
    },
    onChange: (url) => {
      changes.push(url);
    },
    retryIntervalMs: 25,
    refreshIntervalMs: 250,
    scheduler,
  });

  discovery.start();
  await flushAsync();
  assert.equal(calls, 1);
  assert.deepEqual(changes, []);
  assert.equal(scheduler.tasks[0].delayMs, 25);

  await scheduler.runNext();
  assert.equal(calls, 2);
  assert.deepEqual(changes, ["http://127.0.0.1:3003/mcp"]);
  assert.equal(scheduler.tasks[0].delayMs, 250);
});

test("stop clears the pending timer and aborts an in-flight resolution", async () => {
  const scheduler = new FakeScheduler();
  const changes: Array<string | null> = [];
  let capturedSignal: AbortSignal | undefined;
  let resolveInFlight: ((url: string | null) => void) | undefined;
  const discovery = new ServiceDiscovery({
    resolve: (signal) => {
      capturedSignal = signal;
      return new Promise((resolve) => {
        resolveInFlight = resolve;
      });
    },
    onChange: (url) => {
      changes.push(url);
    },
    retryIntervalMs: 10,
    refreshIntervalMs: 20,
    scheduler,
  });

  discovery.start();
  await flushAsync();
  assert.ok(capturedSignal);
  assert.equal(capturedSignal?.aborted, false);

  discovery.stop();
  discovery.stop();
  assert.equal(capturedSignal?.aborted, true);
  resolveInFlight?.("http://127.0.0.1:4444/mcp");
  await flushAsync();

  assert.deepEqual(changes, []);
  assert.equal(discovery.url, null);
  assert.equal(scheduler.tasks.length, 0);
});

test("stop removes a scheduled refresh timer", async () => {
  const scheduler = new FakeScheduler();
  const discovery = new ServiceDiscovery({
    resolve: async () => "http://127.0.0.1:5555/mcp",
    onChange: () => {},
    retryIntervalMs: 10,
    refreshIntervalMs: 20,
    scheduler,
  });

  discovery.start();
  await flushAsync();
  assert.equal(scheduler.tasks.length, 1);

  discovery.stop();
  assert.equal(scheduler.tasks.length, 0);
  await flushAsync();
  assert.equal(discovery.url, "http://127.0.0.1:5555/mcp");
});

test("generation guard ignores an earlier run after stop and restart", async () => {
  const scheduler = new FakeScheduler();
  const pending: Array<{
    signal: AbortSignal;
    resolve: (url: string | null) => void;
  }> = [];
  const changes: Array<string | null> = [];
  const discovery = new ServiceDiscovery({
    resolve: (signal) =>
      new Promise((resolve) => {
        pending.push({ signal, resolve });
      }),
    onChange: (url) => {
      changes.push(url);
    },
    retryIntervalMs: 10,
    refreshIntervalMs: 20,
    scheduler,
  });

  discovery.start();
  await flushAsync();
  assert.equal(pending.length, 1);
  const first = pending[0];

  discovery.stop();
  assert.equal(first.signal.aborted, true);
  discovery.start();
  await flushAsync();
  assert.equal(pending.length, 2);
  const second = pending[1];

  first.resolve("http://127.0.0.1:1111/mcp");
  await flushAsync();
  assert.deepEqual(changes, []);
  assert.equal(discovery.url, null);
  assert.equal(scheduler.tasks.length, 0);

  second.resolve("http://127.0.0.1:2222/mcp");
  await flushAsync();
  assert.deepEqual(changes, ["http://127.0.0.1:2222/mcp"]);
  assert.equal(discovery.url, "http://127.0.0.1:2222/mcp");
  assert.equal(scheduler.tasks.length, 1);
  assert.equal(scheduler.tasks[0].delayMs, 20);
});

test("onChange failures leave the URL unchanged and retry", async () => {
  const scheduler = new FakeScheduler();
  let attempts = 0;
  const changes: string[] = [];
  const discovery = new ServiceDiscovery({
    resolve: async () => "http://127.0.0.1:1234/mcp",
    onChange: (url) => {
      attempts += 1;
      if (attempts === 1) throw new Error("reload failed");
      if (url !== null) changes.push(url);
    },
    retryIntervalMs: 100,
    refreshIntervalMs: 500,
    scheduler,
  });

  discovery.start();
  await flushAsync();
  assert.equal(attempts, 1);
  assert.equal(discovery.url, null);
  assert.equal(scheduler.tasks.length, 1);
  assert.equal(scheduler.tasks[0].delayMs, 100);

  await scheduler.runNext();
  assert.equal(attempts, 2);
  assert.equal(discovery.url, "http://127.0.0.1:1234/mcp");
  assert.deepEqual(changes, ["http://127.0.0.1:1234/mcp"]);
  assert.equal(scheduler.tasks[0].delayMs, 500);
});

test("stop during onChange ignores the outcome and schedules nothing", async () => {
  const scheduler = new FakeScheduler();
  let release: (() => void) | undefined;
  const discovery = new ServiceDiscovery({
    resolve: async () => "http://127.0.0.1:9999/mcp",
    onChange: () =>
      new Promise<void>((resolve) => {
        release = resolve;
      }),
    retryIntervalMs: 10,
    refreshIntervalMs: 20,
    scheduler,
  });

  discovery.start();
  await flushAsync();
  assert.ok(release);

  discovery.stop();
  release?.();
  await flushAsync();

  assert.equal(discovery.url, null);
  assert.equal(scheduler.tasks.length, 0);
});

test("uses bounded default intervals and rejects invalid discovery options", async () => {
  const retryScheduler = new FakeScheduler();
  const discovery = new ServiceDiscovery({
    resolve: async () => null,
    onChange: () => {},
    scheduler: retryScheduler,
  });
  discovery.start();
  await flushAsync();
  assert.equal(retryScheduler.tasks.length, 1);
  assert.equal(retryScheduler.tasks[0].delayMs, DEFAULT_RETRY_INTERVAL_MS);
  discovery.stop();

  const refreshScheduler = new FakeScheduler();
  const found = new ServiceDiscovery({
    resolve: async () => "http://127.0.0.1:8080/mcp",
    onChange: () => {},
    scheduler: refreshScheduler,
  });
  found.start();
  await flushAsync();
  assert.equal(refreshScheduler.tasks.length, 1);
  assert.equal(refreshScheduler.tasks[0].delayMs, DEFAULT_REFRESH_INTERVAL_MS);
  found.stop();

  assert.throws(
    () =>
      new ServiceDiscovery({
        resolve: async () => null,
        onChange: () => {},
        retryIntervalMs: 0,
      }),
  );
  assert.throws(
    () =>
      new ServiceDiscovery({
        resolve: async () => null,
        onChange: () => {},
        refreshIntervalMs: -1,
      }),
  );
  assert.throws(
    () =>
      new ServiceDiscovery({
        resolve: null as unknown as (signal: AbortSignal) => Promise<null>,
        onChange: () => {},
      }),
  );
  assert.throws(
    () =>
      new ServiceDiscovery({
        resolve: async () => null,
        onChange: null as unknown as (url: string | null) => void,
      }),
  );
});
