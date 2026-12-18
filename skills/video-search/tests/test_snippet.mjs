// Offline tests for scripts/snippets/yt_results.js (design §5.6, §8.4).
// The snippet is a classic script, so it is loaded into this context with vm.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const HERE = dirname(fileURLToPath(import.meta.url));
const SKILL_ROOT = join(HERE, "..");
const SNIPPET = join(SKILL_ROOT, "scripts", "snippets", "yt_results.js");
const BROWSE = join(SKILL_ROOT, "scripts", "browse.mjs");
const VIDEO_RENDERER_FIXTURE = join(
  SKILL_ROOT,
  "tests",
  "fixtures",
  "initial_data",
  "videoRenderer.json",
);

const NOW = "2026-11-17T00:00:00.000Z";

vm.runInThisContext(readFileSync(SNIPPET, "utf8"), { filename: SNIPPET });
const { ytExtract } = globalThis;

// Independently derived from the frozen fixture: every object carrying a
// string `videoId` of 11 characters, in depth-first order, first wins.
const EXPECTED_IDS = [
  "vacTeBMiz14", "JWn-bYprT8c", "CzlPxFqZk0w", "0n1-HC25VSk", "kvUFm4Sjj08",
  "gx97F4HGEbg", "_ksWv7oS-Co", "CcjWHQwFOKo", "oZbCvlRr2-M", "7CdUgDICzFI",
  "Zou5CMWOnRc", "AqRhebTbQDw", "K-EiG3J-77k", "fNlj_4kySRM", "wgi9U14Z-sA",
  "pzP7gE1RMtI", "NezUMt3Mi7c", "e8IOFQxvMWg", "1DR6jrrX45c", "nRFO4WNC9Mg",
  "exepUKspIJA", "mLuttJzmKoM", "G3u0O6zcigA", "mxYesjjQAow", "Lc3XtsEACFs",
  "LlXpFk0qqMw", "AkAmSGpwp3g", "gip1bAWIhpY", "F6xcLt-Qrbc", "BsRPH8_LWlI",
  "Lf0QjGCxb-s", "yHAmDYz5gSM", "cF9iWP-zg-c", "bHAPOGGTru8", "Gv58Zy0CWE8",
  "Z2YVyd3tGG0", "i8ssUJUDKXo", "ipDWBTHlouM", "tsde7SRfnEI", "yIQfs8MBmQs",
  "kWweX6cewEk", "bEoCFYjrpwM", "3iFwjyyVNCA", "0xkj6eQdRWQ", "s79yt-9HxdE",
];

function loadFixture() {
  return JSON.parse(readFileSync(VIDEO_RENDERER_FIXTURE, "utf8"));
}

test("videoRenderer fixture yields every expected video id in order", () => {
  const hits = ytExtract(loadFixture(), NOW);
  assert.equal(hits.length, EXPECTED_IDS.length);
  assert.deepEqual(
    hits.map((hit) => hit.videoId),
    EXPECTED_IDS,
  );
});

test("hits carry captured_at and a canonical watch url", () => {
  const hits = ytExtract(loadFixture(), NOW);
  for (const hit of hits) {
    assert.equal(hit.captured_at, NOW);
    assert.equal(hit.url, `https://www.youtube.com/watch?v=${hit.videoId}`);
  }
});

test("videoRenderer text fields are extracted best-effort", () => {
  const first = ytExtract(loadFixture(), NOW)[0];
  assert.equal(first.videoId, "vacTeBMiz14");
  assert.equal(first.title, "Migrating for the AI Era: Is Your New Code AI-Ready?");
  assert.equal(first.channel, "Strumenta");
  assert.equal(first.views_text, "1 view");
  assert.equal(first.published_text, "4h ago");
  assert.equal(first.length_text, "12:00");
});

test("duplicates collapse: one hit per videoId", () => {
  const ids = ytExtract(loadFixture(), NOW).map((hit) => hit.videoId);
  assert.equal(new Set(ids).size, ids.length);
});

test("missing text fields are omitted, never invented", () => {
  const hits = ytExtract(loadFixture(), NOW);
  const bare = hits.find((hit) => hit.videoId === "kvUFm4Sjj08");
  assert.ok(bare, "nested-only videoId must still yield a hit");
  assert.equal("title" in bare, false);
  assert.equal("channel" in bare, false);
  assert.equal("views_text" in bare, false);
});

test("lockupViewModel layout yields ids from synthetic inline data", () => {
  const lockup = {
    contents: [
      {
        lockupViewModel: {
          contentId: "lockup-ignored",
          metadata: { lockupMetadataViewModel: { title: { content: "ignored" } } },
          rendererContext: { commandContext: { onTap: { payload: { videoId: "lockA123456" } } } },
        },
      },
      {
        videoRenderer: {
          videoId: "vidB1234567",
          title: { simpleText: "Simple Title" },
          ownerText: { runs: [{ text: "Chan" }, { text: "nel" }] },
          viewCountText: { simpleText: "7 views" },
        },
      },
      { videoId: "vidB1234567", title: { content: "duplicate loses" } },
      { videoId: "short", title: { content: "not 11 chars" } },
    ],
  };
  const hits = ytExtract(lockup, NOW);
  assert.deepEqual(hits.map((hit) => hit.videoId), ["lockA123456", "vidB1234567"]);
  assert.equal(hits[1].title, "Simple Title");
  assert.equal(hits[1].channel, "Channel");
  assert.equal(hits[1].views_text, "7 views");
  assert.equal(hits[1].captured_at, NOW);
});

test("empty or absent initial data yields no hits", () => {
  assert.deepEqual(ytExtract({}, NOW), []);
  assert.deepEqual(ytExtract(null, NOW), []);
});

// ---------------------------------------------------------------------------
// browse.mjs orchestration tests (D7, D9).
// browse.mjs imports the bare specifier "playwright", so each test copies it
// into a scratch directory beside a stub node_modules/playwright that models
// only the browser surface the driver touches. The stub never encodes the
// asserted outcome; it models close/cookies throwing and a native TimeoutError.
// ---------------------------------------------------------------------------

// The scratch snippet is the real snippet plus a sentinel global, so the test
// can prove the injection loop actually evaluated the snippet source in the page.
const INJECTED_SNIPPET = `${readFileSync(SNIPPET, "utf8")}\nglobalThis.__browseSentinel = "snippet-loaded";\n`;

const STUB_PLAYWRIGHT = `
import vm from "node:vm";
const mode = process.env.STUB_MODE;
function nativeTimeout(where) {
  const error = new Error(where + ": Timeout 50ms exceeded.");
  error.name = "TimeoutError";
  return error;
}
class Page {
  constructor() { this.current = "about:blank"; this.sandbox = vm.createContext({}); }
  async goto(url) { this.current = url; return url; }
  url() { return this.current; }
  setDefaultTimeout() {}
  async evaluate(fn) { return typeof fn === "string" ? vm.runInContext(fn, this.sandbox) : 0; }
  async waitForSelector() { if (mode === "wait-timeout") throw nativeTimeout("page.waitForSelector"); return null; }
  async waitForTimeout() {}
  locator() { return { count: async () => 0, first() { return this; }, click: async () => {} }; }
  getByText() { return this.locator(); }
  async addScriptTag() { throw new Error("Failed to set the 'text' property on 'HTMLScriptElement': This document requires 'TrustedScript' assignment."); }
  async content() { return "<html></html>"; }
}
class Context {
  async addCookies() {}
  async cookies() { return [{ name: "consent", value: "1" }]; }
  async newPage() { return new Page(); }
}
class Browser {
  async newContext() { return new Context(); }
  async close() { if (mode === "close-reject") throw new Error("close failed: target closed"); }
}
export const chromium = {
  async launch() {
    if (mode === "ws") throw new Error("launch called despite PLAYWRIGHT_WS_ENDPOINT");
    return new Browser();
  },
  async connect(endpoint) {
    if (mode !== "ws") throw new Error("unexpected connect");
    if (endpoint !== "ws://browser.test:9222") throw new Error("bad endpoint: " + endpoint);
    return new Browser();
  },
};
`;

function runBrowse(steps, { mode = "ok", extraArgs = [], extraEnv = {} } = {}) {
  const scratch = mkdtempSync(join(tmpdir(), "browse-harness-"));
  try {
    const stubDir = join(scratch, "node_modules", "playwright");
    mkdirSync(stubDir, { recursive: true });
    writeFileSync(
      join(stubDir, "package.json"),
      JSON.stringify({
        name: "playwright",
        version: "1.65.1",
        type: "module",
        exports: { ".": "./index.mjs" },
      }),
    );
    writeFileSync(join(stubDir, "index.mjs"), STUB_PLAYWRIGHT);
    writeFileSync(join(scratch, "browse.mjs"), readFileSync(BROWSE, "utf8"));
    mkdirSync(join(scratch, "snippets"), { recursive: true });
    writeFileSync(join(scratch, "snippets", "yt_results.js"), INJECTED_SNIPPET);
    const result = spawnSync(
      process.execPath,
      [join(scratch, "browse.mjs"), "--steps", JSON.stringify(steps), ...extraArgs],
      { env: { ...process.env, STUB_MODE: mode, ...extraEnv }, encoding: "utf8" },
    );
    return { ...result, lines: result.stdout.trim().split("\n").filter(Boolean) };
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

test("browse harness control: happy path exits 0 with ok true", () => {
  const run = runBrowse([{ goto: "about:blank" }, { eval: "1+1" }]);
  assert.equal(run.status, 0);
  assert.equal(run.lines.length, 1);
  const output = JSON.parse(run.lines[0]);
  assert.equal(output.ok, true);
  assert.equal(output.steps[1].value, 2);
});

test("browse.mjs injects the snippet without addScriptTag under Trusted Types", () => {
  const run = runBrowse([
    { goto: "about:blank" },
    { eval: "globalThis.__browseSentinel", inject: ["snippets/yt_results.js"] },
  ]);
  assert.equal(run.status, 0);
  assert.equal(run.lines.length, 1);
  const output = JSON.parse(run.lines[0]);
  assert.equal(output.ok, true, output.error);
  assert.equal(output.steps[1].value, "snippet-loaded");
});

test("browse.mjs survives a teardown rejection with steps preserved", () => {
  const run = runBrowse([{ goto: "about:blank" }, { eval: "1+1" }], {
    mode: "close-reject",
  });
  assert.equal(run.status, 0);
  assert.equal(run.lines.length, 1);
  const output = JSON.parse(run.lines[0]);
  assert.equal(output.ok, false);
  assert.equal(output.steps.length, 2);
  assert.equal(output.steps[1].value, 2);
  assert.match(output.error, /close/);
});

test("browse.mjs preserves computed steps when saving state fails", () => {
  const missingState = join(
    tmpdir(),
    `browse-state-${process.pid}-${Date.now()}`,
    "state.json",
  );
  const run = runBrowse([{ goto: "about:blank" }, { eval: "1+1" }], {
    extraArgs: ["--state", missingState],
  });
  assert.equal(run.status, 0);
  assert.equal(run.lines.length, 1);
  const output = JSON.parse(run.lines[0]);
  assert.equal(output.ok, false);
  assert.deepEqual(output.steps.map((step) => step.ok), [true, true]);
  assert.equal(output.steps[1].value, 2);
  assert.match(output.error, /save/);
  assert.equal(existsSync(missingState), false);
});

test("browse.mjs maps a Playwright-native timeout to status timeout", () => {
  const run = runBrowse([{ wait: { selector: "#never" } }, { eval: "1+1" }], {
    mode: "wait-timeout",
  });
  assert.equal(run.status, 0);
  assert.equal(run.lines.length, 1);
  const output = JSON.parse(run.lines[0]);
  assert.equal(output.steps[0].error, "timeout");
  assert.equal(output.steps[1].error, "timeout");
});

test("browse.mjs connects to PLAYWRIGHT_WS_ENDPOINT instead of launching", () => {
  const run = runBrowse([{ goto: "about:blank" }, { eval: "1+1" }], {
    mode: "ws",
    extraEnv: { PLAYWRIGHT_WS_ENDPOINT: "ws://browser.test:9222" },
  });
  assert.equal(run.status, 0, run.stderr);
  assert.equal(run.lines.length, 1);
  const output = JSON.parse(run.lines[0]);
  assert.equal(output.ok, true, output.error);
  assert.equal(output.steps[1].value, 2);
});
