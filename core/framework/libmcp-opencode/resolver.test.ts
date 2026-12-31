import assert from "node:assert/strict";
import { test } from "bun:test";

import {
  DEFAULT_MDNS_QUERY_POLICY,
  DNS_TYPE_A,
  DNS_TYPE_PTR,
  DNS_TYPE_SRV,
  DNS_TYPE_TXT,
  parseDnsMessage,
  parseTxtEntries,
  resolveMdnsService,
  type DnsQuestion,
  type MdnsService,
  type ResolveMdnsServiceOptions,
  type UdpSocket,
} from "./index.ts";
import { FakeScheduler, flushAsync } from "./test_support.ts";

const TEST_SERVICE_TYPE = "_libmcp-test._tcp.local.";
const TEST_INSTANCE_NAME = "Test MCP";
const TEST_INSTANCE_FULL_NAME = `${TEST_INSTANCE_NAME}.${TEST_SERVICE_TYPE}`;
const TEST_HOST = "test-host.local";
const TEST_TXT = ["kind=test", "role=primary"];

interface ResponseRecord {
  name: string;
  type: number;
  ptr?: string;
  srv?: { priority?: number; weight?: number; port: number; target: string };
  txt?: string[];
  a?: string;
}

function encodeTestName(name: string): number[] {
  const trimmed = name.endsWith(".") ? name.slice(0, -1) : name;
  const bytes: number[] = [];
  for (const label of trimmed.split(".")) {
    bytes.push(label.length);
    for (let index = 0; index < label.length; index += 1) {
      bytes.push(label.charCodeAt(index));
    }
  }
  bytes.push(0);
  return bytes;
}

function encodeTxt(entries: string[]): number[] {
  const bytes: number[] = [];
  for (const entry of entries) {
    bytes.push(entry.length);
    for (let index = 0; index < entry.length; index += 1) {
      bytes.push(entry.charCodeAt(index));
    }
  }
  return bytes;
}

function encodeResponse(records: ResponseRecord[]): Uint8Array {
  const bytes = [
    0,
    0,
    0x84,
    0,
    0,
    0,
    records.length >> 8,
    records.length & 0xff,
    0,
    0,
    0,
    0,
  ];
  for (const record of records) {
    bytes.push(...encodeTestName(record.name));
    bytes.push(record.type >> 8, record.type & 0xff, 0, 1, 0, 0, 0, 120);
    let rdata: number[] = [];
    if (record.type === DNS_TYPE_PTR) {
      rdata = encodeTestName(record.ptr ?? "");
    } else if (record.type === DNS_TYPE_SRV && record.srv) {
      const port = record.srv.port;
      const priority = record.srv.priority ?? 0;
      const weight = record.srv.weight ?? 0;
      rdata = [
        priority >> 8,
        priority & 0xff,
        weight >> 8,
        weight & 0xff,
        port >> 8,
        port & 0xff,
        ...encodeTestName(record.srv.target),
      ];
    } else if (record.type === DNS_TYPE_TXT) {
      rdata = encodeTxt(record.txt ?? []);
    } else if (record.type === DNS_TYPE_A) {
      rdata = (record.a ?? "127.0.0.1")
        .split(".")
        .map((part) => Number(part));
    }
    bytes.push(rdata.length >> 8, rdata.length & 0xff, ...rdata);
  }
  return Uint8Array.from(bytes);
}

type Responder = (
  questions: DnsQuestion[],
) => Uint8Array | Uint8Array[] | undefined;

class FakeSocket implements UdpSocket {
  sent: Array<{
    questions: DnsQuestion[];
    port: number;
    address: string;
  }> = [];
  bindCalls: Array<{ port: number; address: string }> = [];
  closed = 0;
  responder: Responder | undefined;
  multicastInterfaces: string[] = [];
  interfaceSetBeforeSend: boolean[] = [];
  setMulticastInterface: ((address: string) => void) | undefined;
  private listeners = new Map<string, Set<(...args: any[]) => void>>();

  constructor(withMulticastInterface = true) {
    if (withMulticastInterface) {
      this.setMulticastInterface = (address: string) => {
        this.multicastInterfaces.push(address);
      };
    }
  }

  on(event: string, listener: (...args: any[]) => void): this {
    const set = this.listeners.get(event) ?? new Set();
    set.add(listener);
    this.listeners.set(event, set);
    return this;
  }

  off(event: string, listener: (...args: any[]) => void): this {
    this.listeners.get(event)?.delete(listener);
    return this;
  }

  removeListener(event: string, listener: (...args: any[]) => void): this {
    return this.off(event, listener);
  }

  bind(port: number, address: string, callback: () => void): void {
    this.bindCalls.push({ port, address });
    callback();
  }

  send(
    msg: Uint8Array,
    offset: number,
    length: number,
    port: number,
    address: string,
    callback?: (error: Error | null) => void,
  ): void {
    const packet = msg.slice(offset, offset + length);
    const parsed = parseDnsMessage(packet);
    this.interfaceSetBeforeSend.push(this.multicastInterfaces.length > 0);
    this.sent.push({ questions: parsed.questions, port, address });
    const response = this.responder?.(parsed.questions);
    if (Array.isArray(response)) {
      for (const item of response) this.emitMessage(item);
    } else if (response) {
      this.emitMessage(response);
    }
    callback?.(null);
  }

  close(callback?: () => void): void {
    this.closed += 1;
    callback?.();
  }

  emitMessage(message: Uint8Array): void {
    for (const listener of [...(this.listeners.get("message") ?? [])]) {
      listener(message);
    }
  }
}

interface StandardFixture {
  ptr?: ResponseRecord[] | null;
  service?: ResponseRecord[] | null;
  address?: ResponseRecord[] | null;
}

function ptrRecord(target = TEST_INSTANCE_FULL_NAME): ResponseRecord {
  return { name: TEST_SERVICE_TYPE, type: DNS_TYPE_PTR, ptr: target };
}

function srvRecord(
  port = 41234,
  target = TEST_HOST,
  name = TEST_INSTANCE_FULL_NAME,
): ResponseRecord {
  return {
    name,
    type: DNS_TYPE_SRV,
    srv: { port, target },
  };
}

function txtRecord(
  entries = TEST_TXT,
  name = TEST_INSTANCE_FULL_NAME,
): ResponseRecord {
  return { name, type: DNS_TYPE_TXT, txt: entries };
}

function aRecord(address = "10.20.30.40", name = TEST_HOST): ResponseRecord {
  return { name, type: DNS_TYPE_A, a: address };
}

function standardResponder(fixture: StandardFixture = {}): Responder {
  return (questions) => {
    const types = questions.map((question) => question.type);
    if (types.includes(DNS_TYPE_PTR)) {
      const records = fixture.ptr === undefined ? [ptrRecord()] : fixture.ptr;
      return records && records.length > 0 ? encodeResponse(records) : undefined;
    }
    if (types.includes(DNS_TYPE_SRV) || types.includes(DNS_TYPE_TXT)) {
      const records =
        fixture.service === undefined
          ? [srvRecord(), txtRecord()]
          : fixture.service;
      return records && records.length > 0 ? encodeResponse(records) : undefined;
    }
    if (types.includes(DNS_TYPE_A)) {
      const records =
        fixture.address === undefined ? [aRecord()] : fixture.address;
      return records && records.length > 0 ? encodeResponse(records) : undefined;
    }
    return undefined;
  };
}

async function resolveWith(
  socket: FakeSocket,
  overrides: Partial<ResolveMdnsServiceOptions> = {},
): Promise<MdnsService | null> {
  return resolveMdnsService({
    serviceType: TEST_SERVICE_TYPE,
    instanceName: TEST_INSTANCE_NAME,
    expectedTxt: { kind: "test", role: "primary" },
    timeoutMs: 20,
    attempts: 1,
    retryDelayMs: 0,
    scheduler: new FakeScheduler(),
    createSocket: () => socket,
    ...overrides,
  });
}

test("resolves PTR SRV TXT and A records into a parsed service", async () => {
  const socket = new FakeSocket();
  socket.responder = standardResponder({
    address: [
      aRecord("10.20.30.40"),
      aRecord("10.20.30.41"),
      aRecord("10.20.30.40"),
    ],
  });

  const service = await resolveWith(socket);

  assert.deepEqual(service, {
    serviceType: "_libmcp-test._tcp.local",
    instanceName: TEST_INSTANCE_NAME,
    instanceFullName: `test mcp._libmcp-test._tcp.local`,
    hostname: TEST_HOST,
    port: 41234,
    addresses: ["10.20.30.40", "10.20.30.41"],
    txt: { kind: "test", role: "primary" },
    txtEntries: TEST_TXT,
  });
  assert.equal(socket.closed, 1);
  assert.deepEqual(
    socket.sent.map((packet) => packet.questions.map((question) => question.type)),
    [[DNS_TYPE_PTR], [DNS_TYPE_SRV, DNS_TYPE_TXT], [DNS_TYPE_A]],
  );
  assert.deepEqual(
    socket.sent[0].questions.map((question) => question.name),
    [TEST_SERVICE_TYPE.slice(0, -1)],
  );
  assert.deepEqual(
    socket.sent[1].questions.map((question) => question.name),
    [TEST_INSTANCE_FULL_NAME.slice(0, -1), TEST_INSTANCE_FULL_NAME.slice(0, -1)],
  );
  assert.deepEqual(
    socket.sent[2].questions.map((question) => question.name),
    [TEST_HOST],
  );
  assert.ok(
    socket.sent.every(
      (packet) =>
        packet.port === DEFAULT_MDNS_QUERY_POLICY.port &&
        packet.address === DEFAULT_MDNS_QUERY_POLICY.address,
    ),
  );
  assert.equal(socket.multicastInterfaces.length, 1);
  assert.equal(
    socket.multicastInterfaces[0],
    DEFAULT_MDNS_QUERY_POLICY.interfaceAddress,
  );
  assert.ok(socket.interfaceSetBeforeSend.every((ready) => ready));
  assert.deepEqual(socket.bindCalls, [
    { port: 0, address: DEFAULT_MDNS_QUERY_POLICY.bindAddress },
  ]);
});

test("applies an injected query policy and optional multicast interface", async () => {
  const socket = new FakeSocket();
  socket.responder = standardResponder();
  const service = await resolveWith(socket, {
    queryPolicy: {
      address: "239.1.2.3",
      port: 15353,
      interfaceAddress: "127.0.0.5",
      bindAddress: "127.0.0.1",
    },
  });

  assert.ok(service);
  assert.ok(
    socket.sent.every(
      (packet) => packet.port === 15353 && packet.address === "239.1.2.3",
    ),
  );
  assert.deepEqual(socket.bindCalls, [{ port: 0, address: "127.0.0.1" }]);
  assert.deepEqual(socket.multicastInterfaces, ["127.0.0.5"]);

  const plainSocket = new FakeSocket();
  plainSocket.responder = standardResponder();
  const plainService = await resolveWith(plainSocket, {
    queryPolicy: {
      address: "224.0.0.251",
      port: 5353,
      bindAddress: "0.0.0.0",
    },
  });
  assert.ok(plainService);
  assert.equal(plainSocket.multicastInterfaces.length, 0);

  const noInterfaceSocket = new FakeSocket(false);
  noInterfaceSocket.responder = standardResponder();
  const noInterfaceService = await resolveWith(noInterfaceSocket);
  assert.ok(noInterfaceService);
  assert.equal(noInterfaceSocket.multicastInterfaces.length, 0);
});

test("accepts compressed DNS names and parses typed records", () => {
  const service = encodeTestName(TEST_SERVICE_TYPE);
  const instance = encodeTestName(TEST_INSTANCE_FULL_NAME);
  const ptrRdataOffset = 12 + service.length + 10;
  const record1 = [
    ...service,
    0,
    DNS_TYPE_PTR,
    0,
    1,
    0,
    0,
    0,
    120,
    0,
    instance.length,
    ...instance,
  ];
  const targetName = encodeTestName(TEST_HOST);
  const pointer = [0xc0 | (ptrRdataOffset >> 8), ptrRdataOffset & 0xff];
  const record2 = [
    ...pointer,
    0,
    DNS_TYPE_SRV,
    0,
    1,
    0,
    0,
    0,
    120,
    0,
    6 + targetName.length,
    0,
    0,
    0,
    0,
    0x23,
    0x28,
    ...targetName,
  ];
  const txtData = encodeTxt(TEST_TXT);
  const record3 = [
    ...pointer,
    0,
    DNS_TYPE_TXT,
    0,
    1,
    0,
    0,
    0,
    120,
    0,
    txtData.length,
    ...txtData,
  ];
  const message = Uint8Array.from([
    0,
    0,
    0x84,
    0,
    0,
    0,
    0,
    3,
    0,
    0,
    0,
    0,
    ...record1,
    ...record2,
    ...record3,
  ]);

  const parsed = parseDnsMessage(message);

  assert.equal(parsed.records.length, 3);
  assert.equal(parsed.records[0].ptr, TEST_INSTANCE_FULL_NAME.slice(0, -1));
  assert.equal(parsed.records[1].name, TEST_INSTANCE_FULL_NAME.slice(0, -1));
  assert.equal(parsed.records[1].srv?.port, 9000);
  assert.equal(parsed.records[1].srv?.target, TEST_HOST);
  assert.equal(parsed.records[2].name, TEST_INSTANCE_FULL_NAME.slice(0, -1));
  assert.deepEqual(parsed.records[2].txt, TEST_TXT);
});

test("rejects malformed and truncated DNS messages", () => {
  assert.throws(() => parseDnsMessage(new Uint8Array(11)), /header truncated/);
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 3, 65]),
      ),
    /label truncated/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0xc0, 0xff]),
      ),
    /pointer out of range/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0xc0, 0x0c]),
      ),
    /pointer loop/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([
          0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0,
          0,
        ]),
      ),
    /unsupported DNS record class/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([
          0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 16, 0, 1, 0, 0, 0, 120,
          0, 2, 5, 65,
        ]),
      ),
    /TXT record truncated/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([
          0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 33, 0, 1, 0, 0, 0, 120,
          0, 5, 0, 0, 0, 0, 0,
        ]),
      ),
    /SRV record truncated/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([
          0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 120,
          0, 3, 1, 2, 3,
        ]),
      ),
    /invalid A record length/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([
          0, 0, 0x84, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0,
          0,
        ]),
      ),
    /too many DNS records/,
  );
  assert.throws(
    () =>
      parseDnsMessage(
        Uint8Array.from([
          0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2,
        ]),
      ),
    /unsupported DNS question class/,
  );
});

test("rejects a PTR record for another instance and retries until bounded", async () => {
  const scheduler = new FakeScheduler();
  const socket = new FakeSocket();
  socket.responder = standardResponder({
    ptr: [ptrRecord(`Other.${TEST_SERVICE_TYPE}`)],
  });

  const pending = resolveWith(socket, {
    scheduler,
    timeoutMs: 5,
    attempts: 2,
    retryDelayMs: 0,
  });
  await flushAsync();
  assert.equal(socket.sent.length, 1);
  assert.equal(scheduler.tasks.length, 1);
  assert.equal(scheduler.tasks[0].delayMs, 5);

  await scheduler.runNext();
  await flushAsync();
  assert.equal(socket.sent.length, 2);
  assert.equal(scheduler.tasks.length, 1);

  await scheduler.runNext();
  const service = await pending;

  assert.equal(service, null);
  assert.deepEqual(
    socket.sent.map((packet) => packet.questions[0].type),
    [DNS_TYPE_PTR, DNS_TYPE_PTR],
  );
  assert.equal(socket.closed, 1);
});

test("returns null after bounded attempts when no response arrives", async () => {
  const scheduler = new FakeScheduler();
  const socket = new FakeSocket();
  const pending = resolveWith(socket, {
    scheduler,
    timeoutMs: 7,
    attempts: 3,
    retryDelayMs: 0,
  });
  await flushAsync();

  for (let index = 0; index < 3; index += 1) {
    assert.equal(socket.sent.length, index + 1);
    assert.equal(scheduler.tasks.length, 1);
    assert.equal(scheduler.tasks[0].delayMs, 7);
    await scheduler.runNext();
    await flushAsync();
  }

  const service = await pending;

  assert.equal(service, null);
  assert.equal(socket.sent.length, 3);
  assert.equal(scheduler.tasks.length, 0);
  assert.equal(socket.closed, 1);
});

test("aborting a query ends the wait without further attempts", async () => {
  const socket = new FakeSocket();
  const controller = new AbortController();
  const scheduler = new FakeScheduler();
  socket.responder = () => {
    controller.abort();
    return undefined;
  };

  const service = await resolveMdnsService({
    serviceType: TEST_SERVICE_TYPE,
    instanceName: TEST_INSTANCE_NAME,
    expectedTxt: { kind: "test", role: "primary" },
    timeoutMs: 5_000,
    attempts: 5,
    retryDelayMs: 10,
    scheduler,
    createSocket: () => socket,
    signal: controller.signal,
  });

  assert.equal(service, null);
  assert.equal(socket.sent.length, 1);
  assert.equal(socket.closed, 1);
  assert.equal(scheduler.tasks.length, 0);
});

test("ignores malformed DNS response packets and uses a later valid response", async () => {
  const socket = new FakeSocket();
  const responder = standardResponder();
  socket.responder = (questions) => {
    if (questions.some((question) => question.type === DNS_TYPE_PTR)) {
      const valid = responder(questions);
      return valid ? [Uint8Array.from([0, 1, 2]), valid] : undefined;
    }
    return responder(questions);
  };

  const service = await resolveWith(socket);

  assert.ok(service);
  assert.equal(socket.closed, 1);
});

test("rejects missing or non-matching TXT records and validates TXT entries", async () => {
  const mismatchCases: Array<{
    name: string;
    txt: ResponseRecord;
  }> = [
    { name: "empty", txt: txtRecord([]) },
    { name: "missing key", txt: txtRecord(["kind=test"]) },
    { name: "wrong value", txt: txtRecord(["kind=other", "role=primary"]) },
    {
      name: "malformed",
      txt: txtRecord(["kind=test", "role=primary", "broken"]),
    },
    {
      name: "conflicting",
      txt: txtRecord(["kind=test", "kind=other", "role=primary"]),
    },
  ];
  for (const item of mismatchCases) {
    const socket = new FakeSocket();
    socket.responder = standardResponder({ service: [srvRecord(), item.txt] });
    const service = await resolveWith(socket);
    assert.equal(service, null, `expected null for ${item.name}`);
    assert.equal(socket.closed, 1, `expected close for ${item.name}`);
  }

  const missingSocket = new FakeSocket();
  const scheduler = new FakeScheduler();
  missingSocket.responder = standardResponder({ service: [srvRecord()] });
  const pending = resolveWith(missingSocket, {
    scheduler,
    timeoutMs: 5,
    attempts: 1,
  });
  await flushAsync();
  assert.equal(scheduler.tasks.length, 1);
  await scheduler.runNext();
  assert.equal(await pending, null);
  assert.equal(missingSocket.closed, 1);

  assert.deepEqual(parseTxtEntries([]), {});
  assert.deepEqual(parseTxtEntries(TEST_TXT), {
    kind: "test",
    role: "primary",
  });
  assert.throws(() => parseTxtEntries(["broken"]));
  assert.throws(() => parseTxtEntries(["kind=test", "kind=other"]));
});

test("rejects SRV and TXT records for another instance", async () => {
  const scheduler = new FakeScheduler();
  const socket = new FakeSocket();
  const otherName = `Other.${TEST_SERVICE_TYPE}`;
  socket.responder = standardResponder({
    service: [
      srvRecord(41234, TEST_HOST, otherName),
      txtRecord(TEST_TXT, otherName),
    ],
  });
  const pending = resolveWith(socket, {
    scheduler,
    timeoutMs: 5,
    attempts: 1,
  });
  await flushAsync();
  await scheduler.runNext();

  assert.equal(await pending, null);
  assert.equal(socket.closed, 1);
});

test("rejects invalid SRV ports and missing address records", async () => {
  const portSocket = new FakeSocket();
  portSocket.responder = standardResponder({
    service: [srvRecord(0), txtRecord()],
  });
  assert.equal(await resolveWith(portSocket), null);
  assert.deepEqual(
    portSocket.sent.map((packet) => packet.questions[0].type),
    [DNS_TYPE_PTR, DNS_TYPE_SRV],
  );
  assert.equal(portSocket.closed, 1);

  const scheduler = new FakeScheduler();
  const addressSocket = new FakeSocket();
  addressSocket.responder = standardResponder({ address: null });
  const pending = resolveWith(addressSocket, {
    scheduler,
    timeoutMs: 5,
    attempts: 1,
  });
  await flushAsync();
  assert.equal(addressSocket.sent.length, 3);
  assert.equal(scheduler.tasks.length, 1);
  await scheduler.runNext();

  assert.equal(await pending, null);
  assert.equal(addressSocket.closed, 1);
});

test("accepts services when expected TXT entries are omitted", async () => {
  const socket = new FakeSocket();
  socket.responder = standardResponder({
    service: [srvRecord(), txtRecord(["extra=value"])],
  });

  const service = await resolveWith(socket, { expectedTxt: undefined });

  assert.ok(service);
  assert.deepEqual(service.txt, { extra: "value" });
  assert.deepEqual(service.txtEntries, ["extra=value"]);
});

test("rejects invalid resolver options before creating a socket", async () => {
  let created = 0;
  const createSocket = () => {
    created += 1;
    return new FakeSocket();
  };
  const base = {
    serviceType: TEST_SERVICE_TYPE,
    instanceName: TEST_INSTANCE_NAME,
    createSocket,
  };
  const invalid: ResolveMdnsServiceOptions[] = [
    { ...base, serviceType: "" },
    { ...base, serviceType: "bad\u00e9._tcp.local." },
    { ...base, instanceName: "" },
    { ...base, expectedTxt: { "": "value" } },
    { ...base, expectedTxt: { "bad=key": "value" } },
    { ...base, expectedTxt: { key: "\n" } },
    { ...base, timeoutMs: 0 },
    { ...base, attempts: 11 },
    { ...base, retryDelayMs: -1 },
    {
      ...base,
      queryPolicy: { ...DEFAULT_MDNS_QUERY_POLICY, port: 0 },
    },
  ];

  for (const options of invalid) {
    await assert.rejects(resolveMdnsService(options));
  }
  assert.equal(created, 0);
});
