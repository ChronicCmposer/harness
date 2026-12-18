/* Classic script (no import/export): pure YouTube result extractors on globalThis. */
(function () {
  "use strict";
  var WATCH_URL = "https://www.youtube.com/watch?v=";
  var VIDEO_ID = /^[A-Za-z0-9_-]{11}$/;

  function readText(node) {
    if (!node || typeof node !== "object") return undefined;
    if (Array.isArray(node.runs)) {
      var joined = node.runs.map(function (run) {
        return run && typeof run.text === "string" ? run.text : "";
      }).join("");
      return joined || undefined;
    }
    if (typeof node.simpleText === "string") return node.simpleText;
    if (typeof node.content === "string") return node.content;
    return undefined;
  }
  function simpleText(node) {
    return node && typeof node.simpleText === "string" ? node.simpleText : undefined;
  }
  function put(hit, name, value) {
    if (value !== undefined) hit[name] = value;
    return hit;
  }
  function buildHit(node, videoId, nowIso) {
    var hit = put({ videoId: videoId, url: WATCH_URL + videoId }, "title", readText(node.title));
    put(hit, "channel", readText(node.ownerText) || readText(node.longBylineText) || readText(node.shortBylineText));
    put(hit, "views_text", readText(node.viewCountText));
    put(hit, "published_text", simpleText(node.publishedTimeText));
    put(hit, "length_text", simpleText(node.lengthText));
    hit.captured_at = nowIso;
    return hit;
  }
  function ytExtract(initialData, nowIso) {
    if (!initialData || typeof initialData !== "object") return [];
    var hits = [];
    var seenIds = new Set();
    var seenNodes = new Set();
    function walk(node) {
      if (!node || typeof node !== "object" || seenNodes.has(node)) return;
      seenNodes.add(node);
      var id = node.videoId;
      if (typeof id === "string" && VIDEO_ID.test(id) && !seenIds.has(id)) {
        seenIds.add(id);
        hits.push(buildHit(node, id, nowIso));
      }
      Object.keys(node).forEach(function (key) {
        walk(node[key]);
      });
    }
    walk(initialData);
    return hits;
  }
  function videoIdFromHref(href) {
    if (typeof href !== "string") return undefined;
    var match = /[?&]v=([A-Za-z0-9_-]{11})(?:[&#]|$)/.exec(href);
    return match ? match[1] : undefined;
  }
  function ytExtractDom(document, nowIso) {
    if (!document || typeof document.querySelectorAll !== "function") return [];
    var hits = [];
    var seenIds = new Set();
    var anchors = document.querySelectorAll('a[href*="/watch?v="]');
    Array.prototype.forEach.call(anchors, function (anchor) {
      var videoId = videoIdFromHref(anchor.getAttribute("href"));
      if (!videoId || seenIds.has(videoId)) return;
      seenIds.add(videoId);
      var text = typeof anchor.textContent === "string" ? anchor.textContent.trim() : "";
      var hit = put({ videoId: videoId, url: WATCH_URL + videoId }, "title", text || anchor.getAttribute("title") || undefined);
      hit.captured_at = nowIso;
      hits.push(hit);
    });
    return hits;
  }
  globalThis.ytExtract = ytExtract;
  globalThis.ytExtractDom = ytExtractDom;
})();
