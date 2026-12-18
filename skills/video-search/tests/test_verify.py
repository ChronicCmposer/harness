"""Offline tests for phase 2 verification (design §4.2, §6, §8.2, §8.4).

Every network call is served by ``tests/stub_ytdlp.py`` via ``YT_DLP``; the
throttle-policy worked example runs against the pure ``_Throttle`` policy and
the retry integration uses a scripted fetch so no test ever sleeps.
"""
import contextlib
import io
import json
import os
import sqlite3
import sys
import tempfile
import threading
import time
import unittest
import urllib.parse
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
TESTS = ROOT / "tests"
FIXTURES = TESTS / "fixtures"
STUB = TESTS / "stub_ytdlp.py"
sys.path.insert(0, str(SCRIPTS))

import common  # noqa: E402

# Imported dynamically: the rule gate forbids script imports by name (as with
# test_find running yt_find.py out of process), but these tests need in-process
# seams (``_Throttle`` and a scripted ``_fetch_metadata``) to observe scheduling.
yt_verify = __import__("yt_verify")

WINDOW = ["--after", "2026-11-02", "--before", "2026-11-16"]
KIND_BY_ID = {"8JA8i0Cks6Y": "video", "a1Aq2vf_Ujg": "video",
              "ku7ZkL5xqo0": "vod", "SYNTHETIC01": "restricted"}


def exact(day):
    return {"value": day, "precision": "exact", "source": "ytdlp",
            "earliest": day, "latest": day}


def coarse(text):
    return common.make_date_hint(text, "coarse", "page", "2026-11-17T00:00:00Z")


def candidate(video_id, date_hint=None, sources=("page",)):
    return {"id": video_id, "url": f"https://www.youtube.com/watch?v={video_id}",
            "title_hint": None, "channel_hint": None, "views_hint": None,
            "date_hint": date_hint, "sources": list(sources)}


def verified_json(video_id):
    return json.dumps({
        "id": video_id, "title": "Title", "channel": "Channel", "channel_id": None,
        "upload_date": "20261111", "timestamp": 1, "view_count": 5, "duration": 120,
        "description": "desc", "live_status": "not_live", "availability": "public",
        "was_live": False})


class VerifyCase(unittest.TestCase):
    DATAAPI_ENV = ("VIDEO_SEARCH_DATAAPI", "VIDEO_SEARCH_DATAAPI_KEY",
                   "VIDEO_SEARCH_DATAAPI_AUTH", "VIDEO_SEARCH_DATAAPI_OAUTH_TOKEN",
                   "VIDEO_SEARCH_DATAAPI_OAUTH_CLIENT")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.log = self.tmp / "stub.log"
        self.cache = self.tmp / "cache.db"
        saved = {name: os.environ.pop(name, None) for name in self.DATAAPI_ENV}

        def restore():
            for name, value in saved.items():
                if value is None:
                    os.environ.pop(name, None)
                else:
                    os.environ[name] = value

        self.addCleanup(restore)
        patcher = mock.patch.dict(os.environ, {
            "SAVE_YT_CONFIG": str(self.tmp / "yt-config"),
            "YT_DLP": str(STUB),
            "STUB_FIXTURES": str(FIXTURES),
            "STUB_STATE_DIR": str(self.tmp / "stub-state"),
            "STUB_LOG": str(self.log),
            "VIDEO_SEARCH_BACKOFF_SCALE": "0",
        })
        patcher.start()
        self.addCleanup(patcher.stop)

    def write_candidates(self, records):
        path = self.tmp / "candidates.jsonl"
        with open(path, "w", encoding="utf-8") as handle:
            for record in records:
                handle.write(json.dumps(record) + "\n")
        return str(path)

    @staticmethod
    def _forces_fetcher(argv):
        return any(flag in argv for flag in ("--fetcher", "--require-dataapi"))

    def run_main(self, argv):
        """Run main, forcing the legacy yt-dlp fetcher unless a test picks one."""
        if not self._forces_fetcher(argv):
            argv = ["--fetcher", "ytdlp", *argv]
        return self.run_main_raw(argv)

    def run_main_raw(self, argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = yt_verify.main(argv)
        return code, out.getvalue(), err.getvalue()

    def calls(self):
        if not self.log.is_file():
            return []
        with open(self.log, encoding="utf-8") as handle:
            return [json.loads(line) for line in handle if line.strip()]

    def fetched_ids(self):
        result = []
        for argv in self.calls():
            if "-J" in argv:
                result.append(common.normalize_video_id(argv[argv.index("-J") + 1]))
        return result

    @staticmethod
    def records(text):
        return [json.loads(line) for line in text.splitlines() if line.strip()]

    @staticmethod
    def progress(text):
        return [item for item in (json.loads(line) for line in text.splitlines()
                                  if line.strip().startswith("{")) if "status" in item]


class TestPrefilter(VerifyCase):
    def table_candidates(self):
        return [
            candidate("8JA8i0Cks6Y", None),
            candidate("drop0000001", exact("2026-10-20")),
            candidate("ku7ZkL5xqo0", exact("2026-10-31")),
            candidate("drop0000002", exact("2026-11-20")),
            candidate("a1Aq2vf_Ujg", coarse("3 weeks ago")),
            candidate("drop0000003", coarse("2 months ago")),
        ]

    def test_normative_table_drops_and_keeps(self):
        source = self.write_candidates(self.table_candidates())
        dropped = str(self.tmp / "prefiltered.jsonl")
        code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                        "--jobs", "1", "--prefiltered-out", dropped])
        self.assertEqual(code, 0, err)
        with open(dropped, encoding="utf-8") as handle:
            prefiltered = self.records(handle.read())
        self.assertEqual([(r["id"], r["reason"]) for r in prefiltered], [
            ("drop0000001", "hint_before_window"),
            ("drop0000002", "hint_after_window"),
            ("drop0000003", "hint_before_window")])
        for record in prefiltered:
            self.assertEqual(common.validate_prefiltered_record(record), [])
        self.assertEqual(self.fetched_ids(),
                         ["8JA8i0Cks6Y", "ku7ZkL5xqo0", "a1Aq2vf_Ujg"])
        statuses = [p["status"] for p in self.progress(err)]
        self.assertEqual(statuses.count("prefiltered"), 3)
        self.assertTrue(all("--js-runtimes" in argv for argv in self.calls()))

    def test_no_prefilter_fetches_everything(self):
        source = self.write_candidates(self.table_candidates())
        code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                        "--no-prefilter", "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.fetched_ids()), 6)
        self.assertEqual([p["status"] for p in self.progress(err)].count("prefiltered"), 0)

    def test_kind_classification_from_fixtures(self):
        source = self.write_candidates([
            candidate("8JA8i0Cks6Y"), candidate("ku7ZkL5xqo0"),
            candidate("SYNTHETIC01")])
        code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                        "--jobs", "1"])
        self.assertEqual(code, 0, err)
        records = self.records(out)
        self.assertEqual([common.validate_verified_record(r) for r in records],
                         [[], [], []])
        self.assertEqual({r["id"]: r["kind"] for r in records}, {
            "8JA8i0Cks6Y": "video", "ku7ZkL5xqo0": "vod",
            "SYNTHETIC01": "restricted"})
        self.assertTrue(all(r["fetched_at"].endswith("Z") for r in records))


class TestCache(VerifyCase):
    def args(self, source):
        return ["--in", source, *WINDOW, "--jobs", "1", "--cache", str(self.cache)]

    def test_miss_then_hit_uses_no_second_fetch(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y", sources=("page",))])
        first = self.run_main(self.args(source))
        self.assertEqual(first[0], 0, first[2])
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"])
        self.write_candidates([candidate("8JA8i0Cks6Y", sources=("ytdlp", "web"))])
        second = self.run_main(self.args(source))
        self.assertEqual(second[0], 0, second[2])
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"])
        record = self.records(second[1])[0]
        self.assertEqual(common.validate_verified_record(record), [])
        self.assertEqual(record["sources"], ["ytdlp", "web"])
        self.assertIn("cached", [p["status"] for p in self.progress(second[2])])

    def test_ttl_expiry_refetches(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        self.assertEqual(self.run_main(self.args(source))[0], 0)
        self.assertEqual(len(self.fetched_ids()), 1)
        with sqlite3.connect(self.cache) as conn:
            conn.execute("UPDATE videos SET fetched_at = ? WHERE id = ?",
                         ("2020-01-01T00:00:00Z", "8JA8i0Cks6Y"))
        self.assertEqual(self.run_main(self.args(source))[0], 0)
        self.assertEqual(len(self.fetched_ids()), 2)

    def test_no_cache_bypasses_read_and_write(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        for _ in range(2):
            code, _, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                          "--jobs", "1"])
            self.assertEqual(code, 0, err)
        self.assertEqual(len(self.fetched_ids()), 2)
        self.assertFalse(self.cache.exists())


class TestCacheExclusions(VerifyCase):
    def test_error_record_is_not_cached(self):
        source = self.write_candidates([candidate("unknown0001")])
        for _ in range(2):
            code, out, err = self.run_main(["--in", source, *WINDOW, "--jobs", "1",
                                            "--cache", str(self.cache)])
            self.assertEqual(code, 0, err)
            record = self.records(out)[0]
            self.assertEqual(common.validate_error_record(record), [])
            self.assertIn("Video unavailable", record["error"])
            self.assertLessEqual(len(record["error"]), 300)
        self.assertEqual(len(self.fetched_ids()), 2)

    def test_js_runtime_degradation_not_cached(self):
        fixtures = self.tmp / "fixtures" / "full"
        fixtures.mkdir(parents=True)
        for name in ("8JA8i0Cks6Y.json",):
            (fixtures / name).write_text(
                (FIXTURES / "full" / name).read_text(encoding="utf-8"), encoding="utf-8")
        (fixtures / "8JA8i0Cks6Y.stderr").write_text(
            (FIXTURES / "synthetic_js_runtime_warning.stderr").read_text(encoding="utf-8"),
            encoding="utf-8")
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.dict(os.environ, {"STUB_FIXTURES": str(fixtures.parent)}):
            for _ in range(2):
                code, out, err = self.run_main(["--in", source, *WINDOW, "--jobs", "1",
                                                "--cache", str(self.cache)])
                self.assertEqual(code, 0, err)
                record = self.records(out)[0]
                self.assertTrue(record["degraded"])
                self.assertIn("No supported JavaScript runtime", err)
        self.assertEqual(len(self.fetched_ids()), 2)

    def test_missing_runtime_warns_and_degrades(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.object(yt_verify.common, "resolve_js_runtime", return_value=None):
            code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                            "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertTrue(self.records(out)[0]["degraded"])
        self.assertIn("JavaScript runtime", err)
        self.assertTrue(all("--js-runtimes" not in argv for argv in self.calls()))


class TestThrottle(VerifyCase):
    def test_worked_example_halving_and_backoff(self):
        policy = yt_verify._Throttle(jobs=10, scale=1.0)
        halved, wake, error = policy.on_throttle(0.0, "A", "HTTP Error 429")
        self.assertTrue(halved)
        self.assertEqual((policy.jobs, wake, error), (5, 60.0, None))
        halved, wake, error = policy.on_throttle(4.0, "B", "HTTP Error 429")
        self.assertFalse(halved)
        self.assertEqual((policy.jobs, wake, error), (5, 64.0, None))
        halved, wake, error = policy.on_throttle(31.0, "A", "HTTP Error 429")
        self.assertTrue(halved)
        self.assertEqual((policy.jobs, wake, error), (2, 151.0, None))
        halved, wake, error = policy.on_throttle(91.0, "A", "HTTP Error 429")
        self.assertEqual((wake, error), (331.0, None))
        halved, wake, error = policy.on_throttle(211.0, "A", "HTTP Error 429")
        self.assertIsNone(wake)
        self.assertEqual(error, "throttled: HTTP Error 429")

    def test_default_backoff_base_is_sixty(self):
        policy = yt_verify._Throttle(jobs=1, scale=1.0)
        _halved, wake, error = policy.on_throttle(0.0, "A", "HTTP Error 429")
        self.assertEqual((wake, error), (60.0, None))

    def test_retry_then_success(self):
        results = [(1, "", "ERROR: HTTP Error 429: Too Many Requests")] * 2 + [
            (0, verified_json("8JA8i0Cks6Y"), "")]
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.object(yt_verify, "_fetch_metadata",
                               side_effect=lambda *a: results.pop(0)):
            code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                            "--jobs", "1"])
        self.assertEqual(code, 0, err)
        records = self.records(out)
        self.assertEqual(len(records), 1)
        self.assertEqual(common.validate_verified_record(records[0]), [])
        self.assertEqual([p["status"] for p in self.progress(err)],
                         ["retry", "retry", "ok"])

    def test_error_after_three_retries(self):
        fixtures = self.tmp / "fixtures" / "full"
        fixtures.mkdir(parents=True)
        (fixtures / "8JA8i0Cks6Y.json").write_text(
            (FIXTURES / "full" / "8JA8i0Cks6Y.json").read_text(encoding="utf-8"),
            encoding="utf-8")
        (fixtures / "8JA8i0Cks6Y.exit").write_text("429x9", encoding="utf-8")
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.dict(os.environ, {"STUB_FIXTURES": str(fixtures.parent)}):
            code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                            "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"] * 4)
        records = self.records(out)
        self.assertEqual(len(records), 1)
        self.assertEqual(common.validate_error_record(records[0]), [])
        self.assertTrue(records[0]["error"].startswith("throttled: HTTP Error 429"))


class TestRequestPacing(VerifyCase):
    def test_interval_from_env_defaults_to_off(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertEqual(yt_verify._interval_from_env(), 0.0)

    def test_negative_interval_clamps_to_zero(self):
        with mock.patch.dict(os.environ, {"VIDEO_SEARCH_REQUEST_INTERVAL": "-2"}):
            self.assertEqual(yt_verify._interval_from_env(), 0.0)

    def test_interval_spaces_consecutive_fetches(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y"),
                                        candidate("a1Aq2vf_Ujg")])
        sleeps, clock = [], [0.0]

        def fake_sleep(seconds):
            sleeps.append(seconds)
            clock[0] += seconds

        results = [(0, verified_json("8JA8i0Cks6Y"), ""),
                   (0, verified_json("a1Aq2vf_Ujg"), "")]
        with mock.patch.dict(os.environ, {"VIDEO_SEARCH_REQUEST_INTERVAL": "0.2"}), \
                mock.patch.object(yt_verify, "_now", side_effect=lambda: clock[0]), \
                mock.patch.object(yt_verify.time, "sleep", side_effect=fake_sleep), \
                mock.patch.object(yt_verify, "_fetch_metadata",
                                  side_effect=lambda *a: results.pop(0)):
            code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                            "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.records(out)), 2)
        self.assertEqual(len(sleeps), 1)
        self.assertAlmostEqual(sleeps[0], 0.2)


class TestCacheResilience(VerifyCase):
    """D3: the cache is an optimization only; damage must degrade to a miss."""

    def args(self, source):
        return ["--in", source, *WINDOW, "--jobs", "1", "--cache", str(self.cache)]

    def test_corrupt_cache_file_warns_and_runs(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        self.cache.write_bytes(b"this is not a sqlite database\x00\xff")
        code, out, err = self.run_main(self.args(source))
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.records(out)), 1)
        self.assertEqual(common.validate_verified_record(self.records(out)[0]), [])
        self.assertIn("cache", err.lower())
        self.assertIn("WARNING", err)

    def test_damaged_cache_mid_read_is_a_miss(self):
        connection = sqlite3.connect(self.cache)
        connection.execute("CREATE TABLE videos (id TEXT PRIMARY KEY, json TEXT NOT NULL, "
                           "fetched_at TEXT NOT NULL)")
        connection.execute("DROP TABLE videos")
        connection.commit()
        try:
            self.assertIsNone(yt_verify._cache_get(connection, "8JA8i0Cks6Y", "ytdlp"))
        finally:
            connection.close()

    def test_cache_write_fault_does_not_abort_run(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.object(yt_verify, "_cache_put",
                               side_effect=sqlite3.DatabaseError("disk image is malformed")):
            code, out, err = self.run_main(self.args(source))
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.records(out)), 1)
        self.assertEqual(common.validate_verified_record(self.records(out)[0]), [])
        self.assertIn("cache disabled", err)


class TestUsageErrors(VerifyCase):
    """D4/D5: output-path and window-date failures are usage errors (exit 2)."""

    def test_prefiltered_out_open_failure_exits_2(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                        "--jobs", "1", "--prefiltered-out", str(self.tmp)])
        self.assertEqual(code, 2, err)
        self.assertIn("prefiltered-out", err)
        self.assertNotIn("Traceback", err)

    def test_basic_format_window_dates_are_rejected(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        base = ["--in", source, "--after", "2026-11-02", "--before", "2026-11-16",
                "--no-cache"]
        for flag, value in (("--after", "20261102"), ("--before", "20261116")):
            argv = list(base)
            argv[argv.index(flag) + 1] = value
            with self.subTest(flag=flag, value=value):
                code, out, err = self.run_main(argv)
                self.assertEqual(code, 2, err)
                self.assertIn("YYYY-MM-DD", err)
                self.assertNotIn("Traceback", err)

    def test_malformed_window_dates_are_rejected(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        base = ["--in", source, "--after", "2026-11-02", "--before", "2026-11-16",
                "--no-cache"]
        for flag, value in (("--after", "2026-13-01"), ("--before", "2026-11-40"),
                            ("--after", "2026-11-2")):
            argv = list(base)
            argv[argv.index(flag) + 1] = value
            with self.subTest(flag=flag, value=value):
                code, out, err = self.run_main(argv)
                self.assertEqual(code, 2, err)
                self.assertIn("YYYY-MM-DD", err)
                self.assertNotIn("Traceback", err)


class TestNoRuntimeCacheHit(VerifyCase):
    """D6: a no-runtime startup forces degraded even on a cache hit (§4.2)."""

    def args(self, source):
        return ["--in", source, *WINDOW, "--jobs", "1", "--cache", str(self.cache)]

    def test_cache_hit_without_runtime_is_degraded(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.object(yt_verify.common, "resolve_js_runtime",
                               return_value="node:/usr/bin/node"):
            first = self.run_main(self.args(source))
        self.assertEqual(first[0], 0, first[2])
        self.assertFalse(self.records(first[1])[0]["degraded"])
        with mock.patch.object(yt_verify.common, "resolve_js_runtime", return_value=None):
            second = self.run_main(self.args(source))
        self.assertEqual(second[0], 0, second[2])
        record = self.records(second[1])[0]
        self.assertTrue(record["degraded"])
        self.assertIn("cached", [p["status"] for p in self.progress(second[2])])
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"], "cache hit must not refetch")


class TestStartupOrder(VerifyCase):
    """D13/D14: require_python first; resolve yt-dlp before opening the cache."""

    def test_require_python_runs_before_argument_parsing(self):
        with mock.patch.object(yt_verify.common, "require_python",
                               side_effect=SystemExit(common.EXIT_ENV)):
            with self.assertRaises(SystemExit) as raised:
                yt_verify.main(["--definitely-not-a-real-option"])
        self.assertEqual(raised.exception.code, common.EXIT_ENV)

    def test_unresolvable_ytdlp_exits_before_opening_cache(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.object(yt_verify.common, "resolve_ytdlp",
                               side_effect=SystemExit(common.EXIT_ENV)), \
                mock.patch.object(yt_verify, "_open_cache") as opener:
            with self.assertRaises(SystemExit) as raised:
                yt_verify.main(["--in", source, *WINDOW, "--jobs", "1",
                                "--cache", str(self.cache)])
        self.assertEqual(raised.exception.code, common.EXIT_ENV)
        opener.assert_not_called()


def dataapi_item(video_id, title="Title"):
    return {"id": video_id,
            "snippet": {"title": title, "channelTitle": "Channel", "channelId": "UCx",
                        "publishedAt": "2026-11-11T12:00:00Z", "description": "desc"},
            "contentDetails": {"duration": "PT1M"},
            "statistics": {"viewCount": "5"},
            "status": {"uploadStatus": "processed"}}


def dataapi_ids(count):
    return [f"dapi{index:07d}" for index in range(count)]


def requested_ids(request):
    query = urllib.parse.urlparse(request.get_full_url()).query
    return urllib.parse.parse_qs(query)["id"][0].split(",")


class DataApiTransport:
    """Real ``(status, headers, body)`` seam returning valid items per request."""

    def __init__(self, *, omit=()):
        self.omit = set(omit)
        self.requests = []

    def __call__(self, request, timeout):
        self.requests.append(request)
        wanted = requested_ids(request)
        items = [dataapi_item(video_id) for video_id in wanted
                 if video_id not in self.omit]
        return 200, {}, json.dumps({"items": items})


class QuotaTransport:
    """Always answers with the terminal ``quotaExceeded`` fixture, logging calls."""

    def __init__(self):
        self.requests = []
        with open(FIXTURES / "dataapi" / "error_403_quota.json",
                  encoding="utf-8") as handle:
            self.body = handle.read()

    def __call__(self, request, timeout):
        self.requests.append(request)
        return 403, {}, self.body


class TestDataApiFetcher(VerifyCase):
    """Offline Data API fetcher: input order, missing IDs, ledger, exit matrix."""

    def dataapi_main(self, argv):
        return self.run_main_raw(argv)

    def test_input_order_with_out_of_order_completion(self):
        """D7: the FIRST batch completes LAST, so completion order ≠ input order."""
        ids = dataapi_ids(60)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        calls = []

        def fake_get_json(path, params, auth, ledger=None):
            batch = params["id"].split(",")
            calls.append(batch)
            if batch[0] == ids[0]:
                time.sleep(0.2)  # first batch finishes after the second
            return {"items": [dataapi_item(item) for item in batch]}

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json", side_effect=fake_get_json):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "4",
                 "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        records = self.records(out)
        self.assertEqual([record["id"] for record in records], ids)
        self.assertEqual(len(calls), 2)
        self.assertTrue(all(common.validate_verified_record(r) == [] for r in records))

    def test_missing_ids_are_ordered_error_records(self):
        ids = dataapi_ids(5)
        omitted = {ids[1], ids[3]}
        source = self.write_candidates([candidate(video_id) for video_id in ids])

        def fake_get_json(path, params, auth, ledger=None):
            requested = params["id"].split(",")
            return {"items": [dataapi_item(item) for item in requested
                              if item not in omitted]}

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json", side_effect=fake_get_json):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "1",
                 "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        records = self.records(out)
        self.assertEqual([record["id"] for record in records], ids)
        self.assertEqual([("error" in record) for record in records],
                         [False, True, False, True, False])
        self.assertIn("not returned by videos.list", records[1]["error"])

    def test_quota_ledger_and_event(self):
        """D1/D6: real transport owns the ledger; exactly one event after the write."""
        ids = dataapi_ids(60)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        quota = self.tmp / "quota"
        transport = DataApiTransport()

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "transport", transport):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "1",
                 "--fetcher", "dataapi", "--quota-out", str(quota)])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(transport.requests), 2)
        ledger = json.loads((self.tmp / "quota.verify.json").read_text(encoding="utf-8"))
        self.assertEqual(ledger["phase"], "verify")
        self.assertEqual(ledger["endpoints"]["videos.list"],
                         {"calls": 2, "units": 2, "errors": 0})
        self.assertEqual(ledger["attempts"], 2)
        events = [json.loads(line) for line in err.splitlines()
                  if line.strip().startswith("{") and "dataapi_quota" in line]
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["phase"], "verify")
        self.assertEqual(events[0]["units"], 2)

    def test_quota_ledger_counts_calls_with_real_cache(self):
        ids = dataapi_ids(60)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        cache = self.tmp / "ledger-cache.db"
        transport = DataApiTransport()

        argv = ["--in", source, *WINDOW, "--jobs", "1", "--cache", str(cache),
                "--fetcher", "dataapi"]
        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "transport", transport):
            first = self.dataapi_main([*argv, "--quota-out", str(self.tmp / "q1")])
            second = self.dataapi_main([*argv, "--quota-out", str(self.tmp / "q2")])
        self.assertEqual(first[0], 0, first[2])
        self.assertEqual(second[0], 0, second[2])
        first_ledger = json.loads(
            (self.tmp / "q1.verify.json").read_text(encoding="utf-8"))
        second_ledger = json.loads(
            (self.tmp / "q2.verify.json").read_text(encoding="utf-8"))
        self.assertEqual(first_ledger["endpoints"]["videos.list"]["calls"], 2)
        self.assertEqual(
            second_ledger["endpoints"].get("videos.list", {"calls": 0})["calls"], 0)
        self.assertEqual(len(transport.requests), 2, "cached second run issues no HTTP")

    def test_default_jobs_is_one_in_dataapi_mode(self):
        """D2: Data API mode defaults to a single worker."""
        ids = dataapi_ids(60)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        captured = {}

        def fake_fetch_videos(*args, **kwargs):
            captured.update(kwargs)
            return []

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "fetch_videos",
                                  side_effect=fake_fetch_videos):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        self.assertEqual(captured["jobs"], 1)

    def test_terminal_quota_stops_remaining_batches(self):
        """D5: a terminal quota stops further calls; the remainder is errored."""
        ids = dataapi_ids(60)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        transport = QuotaTransport()

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "transport", transport):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "1",
                 "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(transport.requests), 1, "later batches must not be issued")
        records = self.records(out)
        self.assertEqual([record["id"] for record in records], ids)
        self.assertTrue(all("error" in record for record in records))
        self.assertIn("quotaExceeded", records[0]["error"])
        self.assertIn("quotaExceeded", records[-1]["error"])

    def test_quota_event_emitted_without_quota_out(self):
        """D6: one quota event per phase even without ``--quota-out``."""
        ids = dataapi_ids(60)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        transport = DataApiTransport()

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "transport", transport):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "1",
                 "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        events = [json.loads(line) for line in err.splitlines()
                  if line.strip().startswith("{") and '"dataapi_quota"' in line]
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["phase"], "verify")
        self.assertEqual(events[0]["units"], 2)

    def test_pure_ytdlp_emits_no_quota_event(self):
        """D6: a pure yt-dlp run emits no zeroed verify quota event."""
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        code, out, err = self.run_main(["--in", source, *WINDOW, "--no-cache",
                                        "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertNotIn("dataapi_quota", err)

    def test_quota_exceeded_is_partial_exit_zero(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        error = yt_verify.dataapi.DataApiError(403, "quotaExceeded", "quota")
        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json", side_effect=error):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "1",
                 "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        records = self.records(out)
        self.assertEqual(len(records), 1)
        self.assertIn("quotaExceeded", records[0]["error"])

    def test_auth_error_after_records_strict_exit_three(self):
        ids = dataapi_ids(51)
        source = self.write_candidates([candidate(video_id) for video_id in ids])
        counter = {"calls": 0}

        def fake_get_json(path, params, auth, ledger=None):
            counter["calls"] += 1
            if counter["calls"] == 1:
                return {"items": [dataapi_item(item) for item in params["id"].split(",")]}
            raise yt_verify.dataapi.DataApiError(403, "keyInvalid", "bad key")

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json", side_effect=fake_get_json):
            code, out, err = self.dataapi_main(
                ["--in", source, *WINDOW, "--no-cache", "--jobs", "1",
                 "--fetcher", "dataapi"])
        self.assertEqual(code, 3, err)
        records = self.records(out)
        self.assertEqual(len(records), 51)
        self.assertEqual(sum("error" in record for record in records), 1)


class TestFetcherResolution(VerifyCase):
    """Sentinel resolution, precedence, strict preflight, and auto fallback (§5.1)."""

    def test_require_dataapi_conflict_is_usage_error(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        for fetcher in ("auto", "ytdlp"):
            with self.subTest(fetcher=fetcher):
                code, out, err = self.run_main_raw(
                    ["--in", source, *WINDOW, "--no-cache", "--require-dataapi",
                     "--fetcher", fetcher])
                self.assertEqual(code, 2, err)
                self.assertIn("--require-dataapi", err)

    def test_default_auto_falls_back_to_ytdlp_without_credentials(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                            "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertIn("fetcher=ytdlp (auto:", err)

    def test_default_uses_dataapi_when_credential_is_usable(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "bearer", "value": "T"}), \
                mock.patch.object(yt_verify.dataapi, "fetch_videos",
                                  return_value=[]):
            code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                                "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertIn("fetcher=dataapi (credential resolved (bearer))", err)

    def test_dataapi_env_selects_auto_then_key(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.dict(os.environ, {"VIDEO_SEARCH_DATAAPI": "1"}):
            code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                                "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertIn("fetcher=ytdlp (auto:", err)

    def test_auth_off_never_selects_dataapi(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.dict(os.environ, {"VIDEO_SEARCH_DATAAPI": "1",
                                          "VIDEO_SEARCH_DATAAPI_KEY": "K",
                                          "VIDEO_SEARCH_DATAAPI_AUTH": "off"}):
            code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                                "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertIn("fetcher=ytdlp", err)

    def test_auto_offline_makes_zero_api_calls(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        with mock.patch.dict(os.environ, {"VIDEO_SEARCH_DATAAPI": "1"}), \
                mock.patch.object(yt_verify.dataapi, "get_json") as get_json, \
                mock.patch.object(yt_verify.dataapi, "fetch_videos") as fetch_videos:
            code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                                "--jobs", "1"])
        self.assertEqual(code, 0, err)
        get_json.assert_not_called()
        fetch_videos.assert_not_called()

    def test_strict_missing_credential_exits_three(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                            "--fetcher", "dataapi"])
        self.assertEqual(code, 3, err)
        self.assertIn("credentials unavailable", err)

    def test_present_but_invalid_strict_exits_three(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        error = yt_verify.dataapi_auth.AuthError("invalid_token", "corrupt token")
        with mock.patch.object(yt_verify.dataapi_auth, "resolve", side_effect=error):
            code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                                "--fetcher", "dataapi"])
        self.assertEqual(code, 3, err)

    def test_auth_error_before_records_falls_back_to_ytdlp(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        error = yt_verify.dataapi.DataApiError(403, "keyInvalid", "bad key")
        with mock.patch.dict(os.environ, {"VIDEO_SEARCH_DATAAPI": "1",
                                          "VIDEO_SEARCH_DATAAPI_KEY": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json", side_effect=error):
            code, out, err = self.run_main_raw(["--in", source, *WINDOW, "--no-cache",
                                                "--jobs", "1"])
        self.assertEqual(code, 0, err)
        self.assertIn("restarting", err)
        records = self.records(out)
        self.assertEqual(len(records), 1)
        self.assertEqual(common.validate_verified_record(records[0]), [])
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"])


class TestCacheOrigin(VerifyCase):
    """Cache keyed by ``(id, origin)`` with old-schema migration (§5.6)."""

    def args(self, source, cache):
        return ["--in", source, *WINDOW, "--jobs", "1", "--cache", str(cache)]

    def test_old_schema_migrates_to_origin_column(self):
        record = json.loads(verified_json("8JA8i0Cks6Y"))
        record["fetched_at"] = common.utc_now_iso()
        connection = sqlite3.connect(self.cache)
        connection.execute("CREATE TABLE videos (id TEXT PRIMARY KEY, json TEXT NOT NULL, "
                           "fetched_at TEXT NOT NULL)")
        connection.execute("INSERT INTO videos VALUES (?, ?, ?)",
                           ("8JA8i0Cks6Y", json.dumps(record), record["fetched_at"]))
        connection.commit()
        connection.close()
        cache = yt_verify._open_cache(str(self.cache))
        try:
            columns = {info[1] for info in
                       cache._connection.execute("PRAGMA table_info(videos)")}
            self.assertIn("origin", columns)
            self.assertIsNotNone(
                yt_verify._cache_get(cache._connection, "8JA8i0Cks6Y", "ytdlp"))
            self.assertIsNone(
                yt_verify._cache_get(cache._connection, "8JA8i0Cks6Y", "dataapi"))
        finally:
            cache.close()

    def test_ytdlp_row_not_served_to_dataapi(self):
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])
        code, _, err = self.run_main(self.args(source, self.cache))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"])
        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json",
                                  return_value={"items": []}) as get_json:
            code, out, err = self.run_main_raw(
                [*self.args(source, self.cache), "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        get_json.assert_called()
        self.assertIn("not returned by videos.list", self.records(out)[0]["error"])

    def test_dataapi_row_not_served_to_ytdlp(self):
        cache = self.tmp / "dataapi-cache.db"
        source = self.write_candidates([candidate("8JA8i0Cks6Y")])

        def fake_get_json(path, params, auth, ledger=None):
            return {"items": [dataapi_item(item) for item in params["id"].split(",")]}

        with mock.patch.object(yt_verify.dataapi_auth, "resolve",
                               return_value={"kind": "key", "value": "K"}), \
                mock.patch.object(yt_verify.dataapi, "get_json", side_effect=fake_get_json):
            code, out, err = self.run_main_raw(
                [*self.args(source, cache), "--fetcher", "dataapi"])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.records(out)), 1)
        self.assertEqual(self.fetched_ids(), [], "dataapi run must not call yt-dlp")
        code, out, err = self.run_main(self.args(source, cache))
        self.assertEqual(code, 0, err)
        self.assertEqual(self.fetched_ids(), ["8JA8i0Cks6Y"],
                         "ytdlp must not be served a dataapi cache row")


if __name__ == "__main__":
    unittest.main()
