// Offline tests for scripts/snippets/yt_results.js (design §5.6, §8.4).
// The snippet is a classic script, so it is loaded into this context with vm.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const HERE = dirname(fileURLToPath(import.meta.url));
const SKILL_ROOT = join(HERE, "..");
const SNIPPET = join(SKILL_ROOT, "scripts", "snippets", "yt_results.js");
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
