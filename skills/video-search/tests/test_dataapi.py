"""Offline unit tests for the Data API client and credential resolver (§13)."""
import contextlib
import datetime
import io
import json
import os
import sys
import tempfile
import time
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPTS = os.path.join(ROOT, "scripts")
FIXTURES = os.path.join(ROOT, "tests", "fixtures", "dataapi")
sys.path.insert(0, SCRIPTS)

import common  # noqa: E402
import dataapi  # noqa: E402
import dataapi_auth  # noqa: E402


def fixture(name):
    with open(os.path.join(FIXTURES, name), encoding="utf-8") as handle:
        return json.load(handle)


def items_of(name):
    data = fixture(name)
    return data["items"] if isinstance(data, dict) and "items" in data else data


def epoch(iso_text):
    return int(datetime.datetime.fromisoformat(
        iso_text.replace("Z", "+00:00")).timestamp())


def response(status, body, headers=None):
    if isinstance(body, (dict, list)):
        body = json.dumps(body)
    return status, headers or {}, body


class ScriptedTransport:
    def __init__(self, responses):
        self.responses = list(responses)
        self.requests = []

    def __call__(self, request, timeout):
        self.requests.append(request)
        item = self.responses.pop(0)
        if isinstance(item, Exception):
            raise item
        return item


@contextlib.contextmanager
def clean_env(**values):
    with mock.patch.dict(os.environ, values, clear=True):
        yield


def stderr_of(call, *args, **kwargs):
    buffer = io.StringIO()
    with contextlib.redirect_stderr(buffer):
        result = call(*args, **kwargs)
    return result, buffer.getvalue()


def events(stderr):
    parsed = []
    for line in stderr.splitlines():
        line = line.strip()
        if line.startswith("{"):
            parsed.append(json.loads(line))
    return parsed


class TestDurationParser(unittest.TestCase):
    def test_iso8601_durations(self):
        cases = {"PT15M33S": 933, "PT2H": 7200, "P1DT2H3M4S": 93784,
                 "P0D": 0, "PT0S": 0, "PT1M": 60, "P1DT0S": 86400}
        for text, expected in cases.items():
            self.assertEqual(dataapi.parse_iso8601_duration(text), expected, text)

    def test_garbage_and_absent(self):
        for text in ("", None, "garbage", "PT", "P1Y", "1M", 42):
            self.assertIsNone(dataapi.parse_iso8601_duration(text), text)


class TestSearchParams(unittest.TestCase):
    def test_day_bounds_and_required_params(self):
        params = dataapi.build_search_params(
            "lean", "2024-03-15", "2024-03-16", max_results=40)
        self.assertEqual(params["part"], "snippet")
        self.assertEqual(params["type"], "video")
        self.assertEqual(params["order"], "date")
        self.assertEqual(params["safeSearch"], "none")
        self.assertEqual(params["publishedAfter"], "2024-03-15T00:00:00Z")
        self.assertEqual(params["publishedBefore"], "2024-03-17T00:00:00Z")
        self.assertEqual(params["maxResults"], 40)

    def test_max_results_capped_and_omitted(self):
        self.assertEqual(dataapi.build_search_params(
            "q", "2024-01-01", "2024-01-02", max_results=200)["maxResults"], 50)
        self.assertNotIn("maxResults", dataapi.build_search_params(
            "q", "2024-01-01", "2024-01-02", max_results=None))

    def test_optional_params_and_token(self):
        params = dataapi.build_search_params(
            "q", "2024-01-01", "2024-01-02", max_results=10, page_token="CAUQAA",
            region="GB", relevance_language="en")
        self.assertEqual(params["pageToken"], "CAUQAA")
        self.assertEqual(params["regionCode"], "GB")
        self.assertEqual(params["relevanceLanguage"], "en")


class TestChunked(unittest.TestCase):
    def test_boundaries(self):
        self.assertEqual([len(b) for b in common.chunked(range(100), 50)], [50, 50])
        self.assertEqual([len(b) for b in common.chunked(range(51), 50)], [50, 1])
        self.assertEqual([len(b) for b in common.chunked(range(49), 50)], [49])
        self.assertEqual(list(common.chunked([], 50)), [])
        first = list(common.chunked(range(51), 50))[0]
        self.assertEqual(first[0], 0)
        self.assertEqual(first[-1], 49)


class TestSearchMapper(unittest.TestCase):
    def test_video_item_maps_to_candidate(self):
        items = items_of("search_page.json")
        record = dataapi.parse_search_item(items[0])
        self.assertEqual(record["id"], "SYNTH000001")
        self.assertEqual(record["url"], "https://www.youtube.com/watch?v=SYNTH000001")
        self.assertEqual(record["title_hint"], "Synthetic Video Title Alpha")
        self.assertEqual(record["channel_hint"], "Synthetic Channel Alpha")
        self.assertIsNone(record["views_hint"])
        self.assertEqual(record["date_hint"]["value"], "2024-03-15")
        self.assertEqual(record["date_hint"]["precision"], "exact")
        self.assertEqual(record["date_hint"]["source"], "dataapi")
        self.assertEqual(record["sources"], ["dataapi"])

    def test_non_video_and_invalid_ids_skipped(self):
        items = items_of("search_page.json")
        self.assertIsNone(dataapi.parse_search_item(items[1]))
        self.assertIsNone(dataapi.parse_search_item(
            {"id": {"kind": "youtube#video", "videoId": "short"}}))
        self.assertIsNone(dataapi.parse_search_item({"id": "nope"}))

    def test_short_page_with_token_maps_and_token_is_reusable(self):
        page = fixture("search_page_token.json")
        self.assertLess(len(page["items"]), 50)
        self.assertTrue(page.get("nextPageToken"))
        records = [dataapi.parse_search_item(item) for item in page["items"]]
        self.assertEqual([r["id"] for r in records], ["SYNTH000011", "SYNTH000012"])
        params = dataapi.build_search_params(
            "q", "2024-04-01", "2024-04-30", max_results=2,
            page_token=page["nextPageToken"])
        self.assertEqual(params["pageToken"], "CAUQAA")
        self.assertEqual(params["maxResults"], 2)


class TestVideoMapper(unittest.TestCase):
    def test_full_resource(self):
        item = items_of("videos_full.json")[0]
        record = dataapi.parse_videos([item], {"SYNTH000031": ["ytdlp", "dataapi"]})[0]
        self.assertEqual(set(record), set(common.VerifiedRecord.__annotations__))
        self.assertEqual(record["id"], "SYNTH000031")
        self.assertEqual(record["title"], "Synthetic Full Video Resource")
        self.assertEqual(record["channel"], "Synthetic Channel Delta")
        self.assertEqual(record["channel_id"], "UCSYNTH000000000000031")
        self.assertEqual(record["upload_date"], "20240704")
        self.assertEqual(record["timestamp"], epoch("2024-07-04T16:45:30Z"))
        self.assertEqual(record["view_count"], 1234567)
        self.assertEqual(record["duration"], 181)
        self.assertEqual(record["kind"], "vod")
        self.assertFalse(record["degraded"])
        self.assertEqual(record["sources"], ["ytdlp", "dataapi"])
        self.assertRegex(record["fetched_at"], r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")

    def test_durations_and_view_count_variants(self):
        mapping = {item["id"]: ["dataapi"] for item in items_of("videos_variants.json")}
        records, stderr = stderr_of(dataapi.parse_videos,
                                    items_of("videos_variants.json"), mapping)
        by_id = {record["id"]: record for record in records}
        self.assertEqual(by_id["SYNTH000041"]["duration"], 0)
        self.assertIsNone(by_id["SYNTH000041"]["view_count"])
        self.assertEqual(by_id["SYNTH000042"]["duration"], 0)
        self.assertEqual(by_id["SYNTH000042"]["view_count"], 0)
        self.assertEqual(by_id["SYNTH000043"]["duration"], 60)
        self.assertIsNone(by_id["SYNTH000043"]["view_count"])
        self.assertEqual(by_id["SYNTH000044"]["duration"], 86400)
        self.assertEqual(by_id["SYNTH000044"]["view_count"], 42)
        self.assertIn("non-numeric viewCount", stderr)

    def test_live_upcoming_and_ended_live(self):
        base = {"id": "SYNTH000090", "title": "", "channel": None}
        live = {"id": "SYNTH000091", "snippet": {"liveBroadcastContent": "live"}}
        upcoming = {"id": "SYNTH000092", "snippet": {"liveBroadcastContent": "upcoming"}}
        ended = {"id": "SYNTH000093",
                 "liveStreamingDetails": {"actualStartTime": "2024-01-01T00:00:00Z"}}
        self.assertEqual(dataapi.classify_dataapi_kind(live), "live")
        self.assertEqual(dataapi.classify_dataapi_kind(upcoming), "upcoming")
        self.assertEqual(dataapi.classify_dataapi_kind(ended), "vod")
        self.assertEqual(dataapi.classify_dataapi_kind(base), "video")

    def test_region_and_private_restrictions(self):
        items = items_of("videos_restricted.json")
        mapping = {item["id"]: ["dataapi"] for item in items}
        with clean_env(VIDEO_SEARCH_REGION="US"):
            records, stderr = stderr_of(dataapi.parse_videos, items, mapping)
        by_id = {record["id"]: record for record in records}
        for video_id in ("SYNTH000051", "SYNTH000052", "SYNTH000053", "SYNTH000054"):
            self.assertEqual(by_id[video_id]["kind"], "restricted", video_id)
        self.assertIn("SYNTH000052: region-restricted for US", stderr)
        self.assertIn("SYNTH000053: region-restricted for US", stderr)
        self.assertNotIn("region-restricted", by_id["SYNTH000052"])

        with clean_env():
            unblocked = dataapi.parse_videos(items, mapping)
        self.assertEqual({r["id"]: r["kind"] for r in unblocked}["SYNTH000052"], "video")
        self.assertEqual({r["id"]: r["kind"] for r in unblocked}["SYNTH000053"], "video")

    def test_upload_status_error_records(self):
        items = items_of("videos_upload_status.json")
        mapping = {item["id"]: ["dataapi"] for item in items}
        records = dataapi.parse_videos(items, mapping)
        self.assertEqual(len(records), 5)
        for record, status in zip(records[:4], ("failed", "rejected", "deleted", "uploaded")):
            self.assertIn("error", record)
            self.assertEqual(record["error"], f"videos.list uploadStatus={status}")
            self.assertEqual(set(record), set(common.ErrorRecord.__annotations__))
        self.assertNotIn("error", records[4])
        self.assertEqual(records[4]["view_count"], 7)


class TestRetryTaxonomy(unittest.TestCase):
    def call(self, responses, **kwargs):
        transport = ScriptedTransport(responses)
        result, stderr = stderr_of(
            dataapi.get_json, "videos", {"id": "x"},
            {"kind": "key", "value": "KEY"}, transport=transport,
            clock=lambda: 0.0, sleep=lambda seconds: None, **kwargs)
        return result, transport, stderr

    def test_429_then_ok(self):
        result, transport, stderr = self.call(
            [response(429, {"error": {"errors": [{"reason": "rateLimitExceeded"}]}}),
             response(200, {"items": []})])
        self.assertEqual(result, {"items": []})
        self.assertEqual(len(transport.requests), 2)
        retry = [e for e in events(stderr) if e["event"] == "dataapi_retry"]
        self.assertEqual(len(retry), 1)
        self.assertEqual(retry[0]["status"], 429)
        self.assertEqual(retry[0]["reason"], "rateLimitExceeded")

    def test_503_four_times_terminal(self):
        transport = ScriptedTransport([response(503, "{}") for _ in range(4)])
        sleeps = []
        with self.assertRaises(dataapi.DataApiError) as caught:
            dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                             transport=transport, sleep=sleeps.append,
                             clock=lambda: 0.0)
        self.assertEqual(caught.exception.code, 503)
        self.assertEqual(len(transport.requests), 4)
        self.assertEqual(len(sleeps), 3)

    def test_rate_limit_403_is_retried(self):
        result, transport, _ = self.call(
            [response(403, {"error": {"errors": [{"reason": "userRateLimitExceeded"}]}}),
             response(200, {"ok": True})])
        self.assertEqual(result, {"ok": True})
        self.assertEqual(len(transport.requests), 2)

    def test_quota_terminal_no_retry(self):
        transport = ScriptedTransport([response(403, fixture("error_403_quota.json"))])
        with self.assertRaises(dataapi.DataApiError) as caught:
            dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                             transport=transport, clock=lambda: 0.0,
                             sleep=lambda seconds: None)
        self.assertEqual(caught.exception.reason, "quotaExceeded")
        self.assertEqual(len(transport.requests), 1)

    def test_terminal_auth_reasons(self):
        for name, reason in (("error_403_keyinvalid.json", "keyInvalid"),
                             ("error_403_service_disabled.json", "SERVICE_DISABLED")):
            transport = ScriptedTransport([response(403, fixture(name))])
            with self.assertRaises(dataapi.DataApiError) as caught:
                dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                                 transport=transport, clock=lambda: 0.0,
                                 sleep=lambda seconds: None)
            self.assertEqual(caught.exception.reason, reason)
            self.assertEqual(len(transport.requests), 1)

    def test_200_with_error_body(self):
        transport = ScriptedTransport([response(200, fixture("error_200.json"))])
        with self.assertRaises(dataapi.DataApiError) as caught:
            dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                             transport=transport)
        self.assertEqual(caught.exception.reason, "backendError")

    def test_retry_after_seconds(self):
        sleeps = []
        transport = ScriptedTransport([response(429, "{}", {"Retry-After": "5"}),
                                       response(200, {"ok": True})])
        dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                         transport=transport, sleep=sleeps.append, clock=lambda: 0.0)
        self.assertEqual(sleeps, [5.0])

    def test_retry_after_http_date(self):
        import email.utils
        when = email.utils.formatdate(time.time() + 30, usegmt=True)
        sleeps = []
        transport = ScriptedTransport([response(429, "{}", {"Retry-After": when}),
                                       response(200, {"ok": True})])
        dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                         transport=transport, sleep=sleeps.append, clock=lambda: 0.0)
        self.assertGreaterEqual(sleeps[0], 25)
        self.assertLessEqual(sleeps[0], 35)

    def test_transport_timeout_then_ok(self):
        transport = ScriptedTransport([TimeoutError("timed out"), response(200, {"ok": True})])
        sleeps = []
        result = dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                                  transport=transport, sleep=sleeps.append,
                                  clock=lambda: 0.0)
        self.assertEqual(result, {"ok": True})
        self.assertEqual(len(sleeps), 1)

    def test_400_and_401_not_retried(self):
        for status in (400, 401):
            transport = ScriptedTransport([response(status, "{}")])
            with self.assertRaises(dataapi.DataApiError):
                dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                                 transport=transport, clock=lambda: 0.0,
                                 sleep=lambda seconds: None)
            self.assertEqual(len(transport.requests), 1)

    def test_key_is_header_not_url(self):
        transport = ScriptedTransport([response(200, {"items": []})])
        dataapi.get_json("search", {"q": "x"}, {"kind": "key", "value": "SECRETKEY"},
                         transport=transport)
        url = transport.requests[0].get_full_url()
        headers = dict(transport.requests[0].header_items())
        self.assertNotIn("SECRETKEY", url)
        self.assertNotIn("key=", url)
        self.assertEqual(headers.get("X-goog-api-key"), "SECRETKEY")

    def test_bearer_sets_authorization(self):
        transport = ScriptedTransport([response(200, {"items": []})])
        dataapi.get_json("videos", {}, {"kind": "bearer", "value": "TOKEN"},
                         transport=transport)
        headers = dict(transport.requests[0].header_items())
        self.assertEqual(headers.get("Authorization"), "Bearer TOKEN")


class TestFetchVideos(unittest.TestCase):
    def make_item(self, video_id, **overrides):
        item = {"id": video_id,
                "snippet": {"publishedAt": "2024-01-01T00:00:00Z",
                            "title": f"title-{video_id}", "channelId": "UC" + "0" * 22,
                            "channelTitle": "chan", "description": ""},
                "contentDetails": {"duration": "PT1M"},
                "statistics": {"viewCount": "5"},
                "status": {"uploadStatus": "processed"}}
        item.update(overrides)
        return item

    def test_missing_id_is_error_in_input_order(self):
        ids = ["SYNTH000031", "SYNTH000099", "SYNTH000032"]
        mapping = {video_id: ["dataapi"] for video_id in ids}

        def fake_get_json(path, params, auth, ledger=None):
            wanted = params["id"].split(",")
            return {"items": [self.make_item(v) for v in wanted if v != "SYNTH000099"]}

        with mock.patch.object(dataapi, "get_json", side_effect=fake_get_json):
            records = dataapi.fetch_videos(ids, mapping, {"kind": "key", "value": "K"},
                                           jobs=2, cache=None)
        self.assertEqual([r["id"] for r in records], ids)
        self.assertIn("error", records[1])
        self.assertEqual(
            records[1]["error"],
            "not returned by videos.list (deleted, private, or unavailable)")
        self.assertNotIn("error", records[0])
        self.assertNotIn("error", records[2])

    def test_concurrent_batches_preserve_input_order(self):
        ids = [f"SYN{i:08d}" for i in range(120)]
        mapping = {video_id: ["dataapi"] for video_id in ids}

        def fake_get_json(path, params, auth, ledger=None):
            wanted = params["id"].split(",")
            return {"items": [self.make_item(v) for v in reversed(wanted)]}

        with mock.patch.object(dataapi, "get_json", side_effect=fake_get_json) as called:
            records = dataapi.fetch_videos(ids, mapping, {"kind": "key", "value": "K"},
                                           jobs=4, cache=None)
        self.assertEqual([r["id"] for r in records], ids)
        self.assertEqual(called.call_count, 3)

    def test_zero_survivors_emit_nothing(self):
        with mock.patch.object(dataapi, "get_json") as called:
            self.assertEqual(dataapi.fetch_videos([], {}, {"kind": "key", "value": "K"},
                                                   jobs=3, cache=None), [])
        called.assert_not_called()

    def test_batch_error_maps_to_error_records_no_abort(self):
        ids = ["SYNTH000031", "SYNTH000032"]
        mapping = {video_id: ["dataapi"] for video_id in ids}

        def fake_get_json(path, params, auth, ledger=None):
            raise dataapi.DataApiError(400, "invalid", "bad ids")

        with mock.patch.object(dataapi, "get_json", side_effect=fake_get_json):
            records = dataapi.fetch_videos(ids, mapping, {"kind": "key", "value": "K"},
                                           jobs=1, cache=None)
        self.assertEqual([r["id"] for r in records], ids)
        for record in records:
            self.assertIn("error", record)
            self.assertIn("invalid", record["error"])

    def test_cache_origin_isolation(self):
        class FakeCache:
            def __init__(self):
                self.gets = []
                self.puts = []

            def get(self, video_id, origin):
                self.gets.append((video_id, origin))
                return {"id": video_id, "title": "cached", "channel": None,
                        "channel_id": None, "upload_date": "20240101",
                        "timestamp": 0, "view_count": 0, "duration": 1,
                        "description": "", "kind": "video",
                        "fetched_at": "2024-01-01T00:00:00Z",
                        "sources": ["dataapi"], "degraded": False}

            def put(self, record, origin):
                self.puts.append((record["id"], origin))

        cache = FakeCache()
        with mock.patch.object(dataapi, "get_json") as called:
            records = dataapi.fetch_videos(["SYNTH000031"], {"SYNTH000031": ["dataapi"]},
                                           {"kind": "key", "value": "K"}, jobs=1, cache=cache)
        self.assertEqual(records[0]["title"], "cached")
        called.assert_not_called()
        self.assertEqual(cache.gets, [("SYNTH000031", "dataapi")])
        self.assertTrue(all(origin == "dataapi" for _, origin in cache.puts))

    def test_error_records_not_cached(self):
        class FakeCache:
            def __init__(self):
                self.puts = []

            def get(self, video_id, origin):
                return None

            def put(self, record, origin):
                self.puts.append((record["id"], origin))

        cache = FakeCache()
        item = self.make_item("SYNTH000031", status={"uploadStatus": "failed"})
        with mock.patch.object(dataapi, "get_json", return_value={"items": [item]}):
            records = dataapi.fetch_videos(["SYNTH000031"], {"SYNTH000031": ["dataapi"]},
                                           {"kind": "key", "value": "K"}, jobs=1, cache=cache)
        self.assertIn("error", records[0])
        self.assertEqual(cache.puts, [])

    def test_cache_hit_adopts_current_sources(self):
        """D4: a cache hit must adopt the CURRENT ``sources_by_id`` (§5.3)."""
        class FakeCache:
            def __init__(self):
                self.puts = []

            def get(self, video_id, origin):
                return {"id": video_id, "title": "cached", "channel": None,
                        "channel_id": None, "upload_date": "20240101",
                        "timestamp": 0, "view_count": 0, "duration": 1,
                        "description": "", "kind": "video",
                        "fetched_at": "2024-01-01T00:00:00Z",
                        "sources": ["dataapi"], "degraded": False}

            def put(self, record, origin):
                self.puts.append((record["sources"], origin))

        cache = FakeCache()
        with mock.patch.object(dataapi, "get_json") as called:
            records = dataapi.fetch_videos(
                ["SYNTH000031"], {"SYNTH000031": ["dataapi", "page"]},
                {"kind": "key", "value": "K"}, jobs=1, cache=cache)
        called.assert_not_called()
        self.assertEqual(records[0]["sources"], ["dataapi", "page"])
        self.assertEqual(cache.puts, [(["dataapi", "page"], "dataapi")])

    def test_cache_hit_issues_no_ledger_call(self):
        """Amendment 1: a cached result issues no HTTP call and records nothing."""
        class FakeCache:
            def get(self, video_id, origin):
                return {"id": video_id, "title": "cached", "channel": None,
                        "channel_id": None, "upload_date": "20240101",
                        "timestamp": 0, "view_count": 0, "duration": 1,
                        "description": "", "kind": "video",
                        "fetched_at": "2024-01-01T00:00:00Z",
                        "sources": ["dataapi"], "degraded": False}

            def put(self, record, origin):
                pass

        ledger = dataapi.QuotaLedger()
        with mock.patch.object(dataapi, "get_json") as called:
            dataapi.fetch_videos(["SYNTH000031"], {"SYNTH000031": ["dataapi"]},
                                 {"kind": "key", "value": "K"}, jobs=1,
                                 cache=FakeCache(), ledger=ledger)
        called.assert_not_called()
        self.assertEqual(ledger.snapshot("verify")["endpoints"], {})

    def test_all_missing_batch_is_a_success_call(self):
        """D3: a 2xx batch with zero usable items is a call, not an error."""
        ids = ["SYNTH000031", "SYNTH000032"]
        mapping = {video_id: ["dataapi"] for video_id in ids}
        ledger = dataapi.QuotaLedger()
        scripted = ScriptedTransport([response(200, {"items": []})])
        with mock.patch.object(dataapi, "transport", scripted):
            records = dataapi.fetch_videos(ids, mapping, {"kind": "key", "value": "K"},
                                           jobs=1, cache=None, ledger=ledger)
        self.assertEqual(len(scripted.requests), 1)
        for record in records:
            self.assertIn("error", record)
            self.assertIn("not returned by videos.list", record["error"])
        self.assertEqual(ledger.snapshot("verify")["endpoints"]["videos.list"],
                         {"calls": 1, "units": 1, "errors": 0})


class TestLedgerAccounting(unittest.TestCase):
    """D1: ``get_json`` owns per-attempt accounting when handed a ledger."""

    def test_429_then_200_counts_every_attempt(self):
        ledger = dataapi.QuotaLedger()
        scripted = ScriptedTransport([
            response(429, {"error": {"errors": [{"reason": "rateLimitExceeded"}]}}),
            response(200, {"items": []})])
        result = dataapi.get_json("videos", {"id": "x"},
                                  {"kind": "key", "value": "K"},
                                  transport=scripted, clock=lambda: 0.0,
                                  sleep=lambda seconds: None, ledger=ledger)
        self.assertEqual(result, {"items": []})
        snapshot = ledger.snapshot("verify")
        self.assertEqual(snapshot["endpoints"]["videos.list"],
                         {"calls": 2, "units": 2, "errors": 0})
        self.assertEqual(snapshot["attempts"], 2)
        self.assertEqual(snapshot["retries"], 1)

    def test_terminal_error_counts_one_error_attempt(self):
        ledger = dataapi.QuotaLedger()
        scripted = ScriptedTransport([response(403, fixture("error_403_quota.json"))])
        with self.assertRaises(dataapi.DataApiError):
            dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                             transport=scripted, clock=lambda: 0.0,
                             sleep=lambda seconds: None, ledger=ledger)
        self.assertEqual(ledger.snapshot("verify")["endpoints"]["videos.list"],
                         {"calls": 1, "units": 1, "errors": 1})

    def test_503_exhausted_counts_each_attempt_as_error(self):
        ledger = dataapi.QuotaLedger()
        scripted = ScriptedTransport([response(503, "{}") for _ in range(4)])
        with self.assertRaises(dataapi.DataApiError):
            dataapi.get_json("videos", {}, {"kind": "key", "value": "K"},
                             transport=scripted, clock=lambda: 0.0,
                             sleep=lambda seconds: None, ledger=ledger)
        snapshot = ledger.snapshot("verify")
        self.assertEqual(snapshot["endpoints"]["videos.list"],
                         {"calls": 4, "units": 4, "errors": 1})
        self.assertEqual(snapshot["retries"], 3)


class TestQuotaLedger(unittest.TestCase):
    def build(self):
        ledger = dataapi.QuotaLedger()
        for _ in range(8):
            ledger.record("search.list")
        ledger.record("channels.list")
        ledger.record_error("playlistItems.list")
        ledger.record_retry()
        return ledger

    def test_snapshot_schema(self):
        snapshot = self.build().snapshot("find")
        self.assertEqual(snapshot["phase"], "find")
        self.assertEqual(snapshot["buckets"]["search"], {"calls": 8, "limit": 100})
        self.assertEqual(snapshot["buckets"]["main"], {"units": 2, "limit": 10000})
        self.assertEqual(snapshot["endpoints"]["search.list"],
                         {"calls": 8, "units": 8, "errors": 0})
        self.assertEqual(snapshot["endpoints"]["channels.list"]["units"], 1)
        self.assertEqual(snapshot["endpoints"]["playlistItems.list"]["errors"], 1)
        self.assertEqual(snapshot["attempts"], 10)
        self.assertEqual(snapshot["retries"], 1)

    def test_atomic_write(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "quota.verify.json")
            snapshot = self.build().write(path, "verify")
            with open(path, encoding="utf-8") as handle:
                on_disk = json.load(handle)
            self.assertEqual(on_disk, snapshot)
            self.assertFalse(os.path.exists(path + ".tmp"))

    def test_event_schemas(self):
        ledger = self.build()
        _, stderr = stderr_of(dataapi.emit_dataapi_quota_event, "find", ledger)
        quota = events(stderr)[0]
        self.assertEqual(quota, {"event": "dataapi_quota", "phase": "find",
                                 "search_calls": 8, "units": 2,
                                 "search_limit": 100, "units_limit": 10000})
        _, stderr = stderr_of(dataapi.emit_dataapi_retry_event,
                              "verify", "videos.list", 2, 503, "backendError")
        retry = events(stderr)[0]
        self.assertEqual(retry, {"event": "dataapi_retry", "phase": "verify",
                                 "endpoint": "videos.list", "attempt": 2,
                                 "status": 503, "reason": "backendError"})


class TestScrubber(unittest.TestCase):
    def test_scrubs_keys_tokens_and_client_secrets(self):
        samples = [
            "GET https://www.googleapis.com/youtube/v3/search?key=SECRET123&q=x",
            "Authorization: Bearer SECRETTOKEN",
            '"access_token": "SECRETTOKEN"',
            '"refresh_token": "SECRETREFRESH"',
            '"client_secret": "SECRETCLIENT"',
            "error echoed client_secret=SECRETCLIENT and more",
            "X-Goog-Api-Key: SECRET123",
        ]
        for sample in samples:
            scrubbed = dataapi._scrub(sample)
            for secret in ("SECRET123", "SECRETTOKEN", "SECRETREFRESH", "SECRETCLIENT"):
                self.assertNotIn(secret, scrubbed, sample)
            self.assertIn("[REDACTED]", scrubbed)

    def test_scrubs_token_endpoint_echo_fixture(self):
        scrubbed = dataapi._scrub(json.dumps(fixture("token_error_echo.json")))
        for secret in ("SYNTH_CLIENT_SECRET_SHOULD_BE_SCRUBBED",
                       "SYNTH_ACCESS_TOKEN_SHOULD_BE_SCRUBBED",
                       "SYNTH_REFRESH_TOKEN_SHOULD_BE_SCRUBBED"):
            self.assertNotIn(secret, scrubbed)

    def test_data_api_error_is_scrubbed(self):
        error = dataapi.DataApiError(403, "keyInvalid", "bad request key=SECRET123")
        self.assertNotIn("SECRET123", str(error))
        self.assertNotIn("SECRET123", error.message)


class TokenFiles:
    def __init__(self, directory, *, access_token="old", expires_at=None,
                 refresh_token="refresh", client_secret="CLIENTSECRET"):
        self.token_path = os.path.join(directory, "token.json")
        self.client_path = os.path.join(directory, "client-secret.json")
        with open(self.token_path, "w", encoding="utf-8") as handle:
            json.dump({"refresh_token": refresh_token, "access_token": access_token,
                       "expires_at": time.time() + 3600 if expires_at is None
                       else expires_at}, handle)
        os.chmod(self.token_path, 0o600)
        with open(self.client_path, "w", encoding="utf-8") as handle:
            json.dump({"installed": {"client_id": "cid", "client_secret": client_secret,
                                     "token_uri": "https://token.example/token"}}, handle)
        self.env = {"SAVE_YT_CONFIG": directory,
                    "VIDEO_SEARCH_DATAAPI_OAUTH_TOKEN": self.token_path,
                    "VIDEO_SEARCH_DATAAPI_OAUTH_CLIENT": self.client_path}

    def token(self):
        with open(self.token_path, encoding="utf-8") as handle:
            return json.load(handle)


class TestAuthResolve(unittest.TestCase):
    def test_off_never_selects(self):
        with clean_env(VIDEO_SEARCH_DATAAPI_KEY="KEY"):
            self.assertIsNone(dataapi_auth.resolve(mode="off"))

    def test_auto_uses_key_only(self):
        with clean_env(VIDEO_SEARCH_DATAAPI_KEY="KEY"):
            self.assertEqual(dataapi_auth.resolve(mode="auto"),
                             {"kind": "key", "value": "KEY"})

    def test_auto_missing_key_is_none_and_offline(self):
        with clean_env():
            with mock.patch.object(dataapi_auth, "token_transport") as token_call, \
                    mock.patch.object(dataapi, "transport") as api_call:
                self.assertIsNone(dataapi_auth.resolve(mode="auto"))
                self.assertIsNone(dataapi_auth.resolve(mode="auto", strict=True))
        token_call.assert_not_called()
        api_call.assert_not_called()

    def test_default_mode_prefers_oauth_token(self):
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory, access_token="DEFAULT")
            with clean_env(**files.env), \
                    mock.patch.object(dataapi_auth, "token_transport") as token_call:
                resolved = dataapi_auth.resolve()
        self.assertEqual(resolved, {"kind": "bearer", "value": "DEFAULT"})
        token_call.assert_not_called()

    def test_default_without_token_is_key_only_auto(self):
        with tempfile.TemporaryDirectory() as directory:
            with clean_env(SAVE_YT_CONFIG=directory,
                           VIDEO_SEARCH_DATAAPI_KEY="KEY"):
                resolved = dataapi_auth.resolve()
        self.assertEqual(resolved, {"kind": "key", "value": "KEY"})

    def test_key_missing_config_error(self):
        with clean_env():
            self.assertIsNone(dataapi_auth.resolve(mode="key"))
            with self.assertRaises(dataapi_auth.AuthError) as caught:
                dataapi_auth.resolve(mode="key", strict=True)
        self.assertEqual(caught.exception.code, "missing_key")

    def test_discovery_never_raises(self):
        with clean_env(SAVE_YT_CONFIG="/nonexistent-video-search-test"):
            self.assertIsNone(dataapi_auth.resolve(mode="key", purpose="discovery",
                                                   strict=True))
            self.assertIsNone(dataapi_auth.resolve(mode="oauth", purpose="discovery",
                                                   strict=True))

    def test_oauth_loads_valid_token_without_refresh(self):
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory, access_token="VALID")
            with clean_env(**files.env), \
                    mock.patch.object(dataapi_auth, "token_transport") as token_call:
                resolved = dataapi_auth.resolve(mode="oauth")
        self.assertEqual(resolved, {"kind": "bearer", "value": "VALID"})
        token_call.assert_not_called()


class TestOAuthRefresh(unittest.TestCase):
    def test_refresh_persists_atomically_with_0600(self):
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory, expires_at=time.time() - 10)
            transport = ScriptedTransport([response(
                200, {"access_token": "NEW", "expires_in": 3600})])
            with clean_env(**files.env), \
                    mock.patch.object(dataapi_auth, "token_transport", transport):
                token = dataapi_auth.load_oauth_token()
            self.assertEqual(token, "NEW")
            persisted = files.token()
            self.assertEqual(persisted["access_token"], "NEW")
            self.assertGreater(persisted["expires_at"], time.time())
            self.assertEqual(os.stat(files.token_path).st_mode & 0o777, 0o600)
            self.assertFalse(os.path.exists(files.token_path + ".tmp"))

    def test_invalid_grant_only_under_oauth(self):
        body = fixture("token_error_echo.json")
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory, expires_at=time.time() - 10)
            with clean_env(**files.env), \
                    mock.patch.object(dataapi_auth, "token_transport",
                                      side_effect=[response(400, body)] * 2):
                self.assertIsNone(dataapi_auth.resolve(mode="oauth"))
                with self.assertRaises(dataapi_auth.AuthError) as caught:
                    dataapi_auth.resolve(mode="oauth", strict=True)
        error = caught.exception
        self.assertEqual(error.code, "invalid_client")
        for secret in ("SYNTH_CLIENT_SECRET_SHOULD_BE_SCRUBBED",
                       "SYNTH_ACCESS_TOKEN_SHOULD_BE_SCRUBBED"):
            self.assertNotIn(secret, str(error))

    def test_auto_never_reads_oauth_token(self):
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory, expires_at=time.time() - 10)
            with clean_env(**files.env), \
                    mock.patch.object(dataapi_auth, "token_transport") as token_call:
                self.assertIsNone(dataapi_auth.resolve(mode="auto"))
        token_call.assert_not_called()

    def test_lock_unavailable_keeps_token_in_memory(self):
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory, expires_at=time.time() - 10)
            transport = ScriptedTransport([response(
                200, {"access_token": "MEMORY", "expires_in": 3600})])
            with clean_env(**files.env), \
                    mock.patch.object(dataapi_auth, "token_transport", transport), \
                    mock.patch.object(dataapi_auth.fcntl, "flock",
                                      side_effect=BlockingIOError("busy")):
                token = dataapi_auth.load_oauth_token()
            self.assertEqual(token, "MEMORY")
            self.assertEqual(files.token()["access_token"], "old")

    def test_corrupt_token_is_invalid(self):
        with tempfile.TemporaryDirectory() as directory:
            files = TokenFiles(directory)
            with open(files.token_path, "w", encoding="utf-8") as handle:
                handle.write("{not json")
            with clean_env(**files.env):
                self.assertIsNone(dataapi_auth.resolve(mode="oauth"))
                with self.assertRaises(dataapi_auth.AuthError) as caught:
                    dataapi_auth.resolve(mode="oauth", strict=True)
        self.assertEqual(caught.exception.code, "invalid_token")


class TestPublishedAtParity(unittest.TestCase):
    def test_documented_divergence_mapping(self):
        cases = {
            "published_private_to_public.json": ("20250214", "video"),
            "published_unlisted.json": ("20250301", "video"),
            "published_premiere.json": ("20250420", "vod"),
        }
        for name, (upload_date, kind) in cases.items():
            item = items_of(name)[0]
            record = dataapi.parse_videos([item], {item["id"]: ["dataapi"]})[0]
            self.assertEqual(record["upload_date"], upload_date, name)
            self.assertEqual(record["timestamp"], epoch(item["snippet"]["publishedAt"]), name)
            self.assertEqual(record["kind"], kind, name)


if __name__ == "__main__":
    unittest.main()
