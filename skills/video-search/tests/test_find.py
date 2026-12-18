"""Discovery tests for ``scripts/yt_find.py`` (design §4.1, §8.4 find).

All tests are offline: yt-dlp is replaced by ``tests/stub_ytdlp.py`` and RSS is
served from ``tests/fixtures/rss/`` through ``--rss-base``. Nothing here opens a
socket or imports a network module.
"""
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
TESTS = ROOT / "tests"
FIXTURES = TESTS / "fixtures"
sys.path.insert(0, str(SCRIPTS))

import common  # noqa: E402

DATAAPI_ENV = ("VIDEO_SEARCH_DATAAPI", "VIDEO_SEARCH_DATAAPI_KEY",
               "VIDEO_SEARCH_DATAAPI_AUTH", "VIDEO_SEARCH_DATAAPI_OAUTH_TOKEN",
               "VIDEO_SEARCH_DATAAPI_OAUTH_CLIENT")

JOB = FIXTURES / "synthetic_job.json"
PAGE = FIXTURES / "synthetic_hits_page.txt"
WEB = FIXTURES / "synthetic_hits_web.txt"
ALL_LINES = FIXTURES / "synthetic_hits_all_lines.txt"
CHANNELS = FIXTURES / "synthetic_channels.txt"
RSS_DIR = FIXTURES / "rss"

CANDIDATE_KEYS = {"id", "url", "title_hint", "channel_hint", "views_hint",
                  "date_hint", "sources"}

# Models the installed real yt-dlp 2026.10.21: it rejects the legacy
# ``ytsearchdate<N>:`` prefix but supports ``ytsearch<N>:``. Not a fixture
# lookup: the only behaviour it encodes is the documented scheme rejection.
FAKE_YTDLP = '''import json
import os
import sys

argv = sys.argv[1:]
log = os.environ.get("FAKE_YTDLP_LOG")
if log:
    with open(log, "a", encoding="utf-8") as handle:
        handle.write(json.dumps(argv) + "\\n")
if os.environ.get("FAKE_YTDLP_MODE") == "network":
    print("ERROR: Unable to download API page: HTTP Error 429: Too Many Requests",
          file=sys.stderr)
    raise SystemExit(1)
if any(arg.startswith("ytsearchdate") for arg in argv):
    print('ERROR: Unable to handle request: Unsupported url scheme: "ytsearchdate"',
          file=sys.stderr)
    raise SystemExit(1)
print(json.dumps({"id": "bs5snugP1VA", "title": "Fallback hit",
                  "channel": "Chan", "view_count": 5,
                  "upload_date": "20261114"}))
'''


def find_script():
    return str(SCRIPTS / "yt_find.py")


DATAAPI_FLAGS = ("--dataapi", "--no-dataapi",
                 "--dataapi-channels", "--no-dataapi-channels")


def run_find(argv, extra_env=None, allow_defaults=False):
    if not allow_defaults and not any(flag in argv for flag in DATAAPI_FLAGS):
        argv = ["--no-dataapi", "--no-dataapi-channels", *argv]
    env = dict(os.environ)
    for key in DATAAPI_ENV:
        env.pop(key, None)
    env["SAVE_YT_CONFIG"] = tempfile.mkdtemp(prefix="find-oauth-")
    env["YT_DLP"] = str(TESTS / "stub_ytdlp.py")
    env["STUB_FIXTURES"] = str(FIXTURES)
    env["STUB_STATE_DIR"] = tempfile.mkdtemp(prefix="find-stub-")
    env.update(extra_env or {})
    return subprocess.run([sys.executable, find_script(), *argv],
                          capture_output=True, text=True, env=env, timeout=180)


def jsonl(text):
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def summaries(result):
    rows = []
    for line in result.stderr.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(value, dict) and "source" in value:
            rows.append(value)
    return {row["source"]: row for row in rows}


def write_temp(directory, name, text):
    path = Path(directory) / name
    path.write_text(text, encoding="utf-8")
    return path


def job_with_queries(directory, queries):
    job = {"topic": "migrating legacy code with llms", "queries": queries,
           "window": {"after": "2026-11-02", "before": "2026-11-16"},
           "max_per_query": 40}
    return write_temp(directory, "job.json", json.dumps(job))


class FindTestBase(unittest.TestCase):
    def assert_valid_candidates(self, result):
        records = jsonl(result.stdout)
        for record in records:
            self.assertEqual(common.validate_candidate_record(record), [], record)
        return records


class TestPipeline(FindTestBase):
    def test_fixture_pipeline_validates_and_summarises(self):
        with tempfile.TemporaryDirectory() as tmp:
            summary_out = Path(tmp) / "sources.json"
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--web-hits", str(WEB), "--channels", str(CHANNELS),
                               "--summary-out", str(summary_out)])
            self.assertEqual(result.returncode, 0, result.stderr)
            records = self.assert_valid_candidates(result)
            self.assertTrue(records)
            self.assertEqual(len({r["id"] for r in records}), len(records),
                             "output must be deduped by id")

            on_stderr = summaries(result)
            self.assertEqual(set(on_stderr), set(common.SOURCES))
            written = json.loads(summary_out.read_text(encoding="utf-8"))
            self.assertEqual(len(written), len(common.SOURCES))
            for record in written:
                self.assertEqual(common.validate_source_summary(record), [], record)
            self.assertEqual(written, list(on_stderr.values()))

    def test_record_surface_is_exactly_candidate_record(self):
        result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                           "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        for record in self.assert_valid_candidates(result):
            self.assertEqual(set(record), CANDIDATE_KEYS)
            self.assertTrue(record["sources"])
            self.assertIn(record["id"], record["url"])
            self.assertNotIn("upload_date", record)
            self.assertNotIn("view_count", record)

    def test_source_summary_statuses_on_fixture_pipeline(self):
        result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                           "--web-hits", str(WEB), "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        by_source = summaries(result)
        self.assertEqual(by_source["ytdlp"]["status"], "ok")
        self.assertEqual(by_source["page"]["status"], "ok")
        self.assertEqual(by_source["web"]["status"], "failed")
        self.assertIn("web tool unavailable in test", by_source["web"]["note"])
        self.assertEqual(by_source["rss"]["status"], "skipped")
        self.assertEqual(by_source["rss"]["note"], "no channel tags matched")

    def test_output_order_is_first_sighting_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            job = job_with_queries(tmp, ["no fixture alpha", "no fixture beta",
                                         "no fixture gamma"])
            page = write_temp(tmp, "page.txt", "\n".join([
                json.dumps({"url": "https://youtu.be/CKC47S92wA4", "title": "First"}),
                json.dumps({"url": "https://youtu.be/AOBbD7YJLIc", "title": "Second"})]))
            result = run_find(["--job", str(job), "--page-hits", str(page),
                               "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            records = self.assert_valid_candidates(result)
            self.assertEqual([r["id"] for r in records],
                             ["CKC47S92wA4", "AOBbD7YJLIc"])


class TestSearchPrefixFallback(FindTestBase):
    """D24: real yt-dlp rejects ``ytsearchdate``; discovery must fall back."""

    def test_unsupported_ytsearchdate_falls_back_to_ytsearch(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake = write_temp(tmp, "fake_ytdlp.py", FAKE_YTDLP)
            job = job_with_queries(tmp, ["fallback alpha", "fallback beta",
                                         "fallback gamma"])
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)],
                              extra_env={"YT_DLP": str(fake)})
            self.assertEqual(result.returncode, 0, result.stderr)
            summary = summaries(result)["ytdlp"]
            self.assertEqual(summary["status"], "ok", summary)
            self.assertGreater(summary["candidates"], 0)
            ids = {record["id"] for record in self.assert_valid_candidates(result)}
            self.assertIn("bs5snugP1VA", ids)

    def test_fallback_emits_one_stderr_warning_and_keeps_stdout_jsonl(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake = write_temp(tmp, "fake_ytdlp.py", FAKE_YTDLP)
            job = job_with_queries(tmp, ["fallback alpha", "fallback beta",
                                         "fallback gamma"])
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)],
                              extra_env={"YT_DLP": str(fake)})
            self.assertEqual(result.returncode, 0, result.stderr)
            warnings = [line for line in result.stderr.splitlines()
                        if "falling back to ytsearch" in line]
            self.assertEqual(len(warnings), 1, result.stderr)
            for line in result.stdout.splitlines():
                self.assertIsInstance(json.loads(line), dict)

    def test_non_scheme_error_does_not_retry_with_ytsearch(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake = write_temp(tmp, "fake_ytdlp.py", FAKE_YTDLP)
            log = Path(tmp) / "calls.jsonl"
            job = job_with_queries(tmp, ["network alpha", "network beta",
                                         "network gamma"])
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)],
                              extra_env={"YT_DLP": str(fake),
                                         "FAKE_YTDLP_MODE": "network",
                                         "FAKE_YTDLP_LOG": str(log)})
            self.assertEqual(result.returncode,
                             common.EXIT_TOTAL_SOURCE_FAILURE, result.stderr)
            summary = summaries(result)["ytdlp"]
            self.assertEqual(summary["status"], "failed", summary)
            calls = jsonl(log.read_text(encoding="utf-8"))
            self.assertEqual(len(calls), 3, "one yt-dlp call per query, no retry")
            for argv in calls:
                self.assertTrue(any(a.startswith("ytsearchdate40:") for a in argv), argv)
                self.assertFalse(any(a.startswith("ytsearch40:") for a in argv), argv)


class TestDedupe(FindTestBase):
    def test_sources_merge_in_fixed_source_order_and_first_hints_win(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = write_temp(tmp, "page.txt", json.dumps({
                "url": "https://www.youtube.com/watch?v=AOBbD7YJLIc",
                "title": "page title must not overwrite ytdlp",
                "channel": "Page Channel",
                "views_text": "2K views",
                "published_text": "3 days ago",
                "captured_at": "2026-11-17T00:00:00Z"}) + "\n")
            web = write_temp(tmp, "web.txt", json.dumps({
                "url": "https://youtu.be/AOBbD7YJLIc", "title": "web title"}) + "\n")
            result = run_find(["--job", str(JOB), "--page-hits", str(page),
                               "--web-hits", str(web), "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            record = next(r for r in self.assert_valid_candidates(result)
                          if r["id"] == "AOBbD7YJLIc")
            self.assertEqual(record["sources"], ["ytdlp", "page", "web"])
            self.assertEqual(record["title_hint"], "Migrating Legacy Code Just Got Easier")
            self.assertEqual(record["channel_hint"], "Syntax")
            self.assertEqual(record["views_hint"], 11966)
            self.assertEqual(record["date_hint"]["precision"], "coarse")
            self.assertEqual(record["date_hint"]["value"], "2026-11-14")

    def test_later_sighting_fills_null_hints_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = write_temp(tmp, "page.txt", json.dumps({
                "videoId": "ANOTHERVID1", "title": "page title"}) + "\n")
            web = write_temp(tmp, "web.txt", json.dumps({
                "url": "https://youtu.be/ANOTHERVID1",
                "published_text": "3 days ago",
                "captured_at": "2026-11-17T00:00:00Z"}) + "\n")
            result = run_find(["--job", str(JOB), "--page-hits", str(page),
                               "--web-hits", str(web), "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            record = next(r for r in self.assert_valid_candidates(result)
                          if r["id"] == "ANOTHERVID1")
            self.assertEqual(record["sources"], ["page", "web"])
            self.assertEqual(record["title_hint"], "page title")
            self.assertEqual(record["date_hint"]["value"], "2026-11-14")


class TestHitsLineTypes(FindTestBase):
    def test_every_hits_line_type_including_raw_browse_steps(self):
        result = run_find(["--job", str(JOB), "--page-hits", str(ALL_LINES),
                           "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        records = self.assert_valid_candidates(result)
        ids = {r["id"] for r in records}
        self.assertIn("8JA8i0Cks6Y", ids)
        for dropped in ("ANOTHERVID1", "SHORTVID001", "EMBEDVID001",
                        "PLAINURL001", "SHORTURL001"):
            self.assertNotIn(dropped, ids)
        by_source = summaries(result)
        self.assertEqual(by_source["page"]["status"], "degraded")
        self.assertIn("agent reported bot check", by_source["page"]["note"])
        self.assertIn("ignoring hit", result.stderr)


class TestTitlelessHits(FindTestBase):
    def test_titleless_teaser_hit_is_dropped_at_ingestion(self):
        with tempfile.TemporaryDirectory() as tmp:
            page = write_temp(tmp, "page.txt", "\n".join([
                json.dumps({"videoId": "FULLHIT0001", "title": "Real tile",
                            "published_text": "3 days ago",
                            "captured_at": "2026-11-17T00:00:00Z"}),
                json.dumps({"videoId": "TEASER00001"}),
            ]))
            result = run_find(["--job", str(JOB), "--page-hits", str(page),
                               "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            records = self.assert_valid_candidates(result)
            page_ids = {r["id"] for r in records if "page" in r["sources"]}
            self.assertEqual(page_ids, {"FULLHIT0001"})
            self.assertNotIn("TEASER00001", {r["id"] for r in records})
            summary = summaries(result)["page"]
            self.assertEqual(summary["candidates"], 1)


class TestStatusDerivation(FindTestBase):
    def test_not_provided_when_flags_absent(self):
        result = run_find(["--job", str(JOB), "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        by_source = summaries(result)
        self.assertEqual(by_source["page"]["status"], "not_provided")
        self.assertEqual(by_source["web"]["status"], "not_provided")
        self.assertIsNone(by_source["page"]["note"])

    def test_failed_when_no_valid_hits_with_reason(self):
        with tempfile.TemporaryDirectory() as tmp:
            web = write_temp(tmp, "web.txt", "# failed: boom\nnot a video url\n")
            result = run_find(["--job", str(JOB), "--web-hits", str(web),
                               "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            summary = summaries(result)["web"]
            self.assertEqual(summary["status"], "failed")
            self.assertEqual(summary["candidates"], 0)
            self.assertEqual(summary["note"], "boom")

    def test_failed_note_defaults_to_no_valid_hits(self):
        with tempfile.TemporaryDirectory() as tmp:
            web = write_temp(tmp, "web.txt", "not a video url\n")
            result = run_find(["--job", str(JOB), "--web-hits", str(web),
                               "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            summary = summaries(result)["web"]
            self.assertEqual(summary["status"], "failed")
            self.assertEqual(summary["note"], "no valid hits")

    def test_ytdlp_degraded_when_a_query_has_no_fixture(self):
        with tempfile.TemporaryDirectory() as tmp:
            job = job_with_queries(tmp, ["AI code modernization",
                                         "no fixture alpha", "no fixture beta"])
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, 0, result.stderr)
            by_source = summaries(result)
            self.assertEqual(by_source["ytdlp"]["status"], "degraded")
            self.assertEqual(by_source["ytdlp"]["queries"], 3)
            self.assertTrue(self.assert_valid_candidates(result))

    def test_rss_skipped_when_no_channel_tags_match(self):
        result = run_find(["--job", str(JOB), "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        summary = summaries(result)["rss"]
        self.assertEqual(summary["status"], "skipped")
        self.assertEqual(summary["note"], "no channel tags matched")
        self.assertEqual(summary["candidates"], 0)

    def test_rss_ok_from_local_feed_with_term_filter(self):
        with tempfile.TemporaryDirectory() as tmp:
            channels = write_temp(
                tmp, "channels.txt", "UC9rJrMVgcXTfa8xuMnbhAEA ai  # Pivot to AI\n")
            result = run_find(["--job", str(JOB), "--channels", str(channels),
                               "--rss-base", str(RSS_DIR)])
            self.assertEqual(result.returncode, 0, result.stderr)
            summary = summaries(result)["rss"]
            self.assertEqual(summary["status"], "ok")
            self.assertGreater(summary["candidates"], 0)
            rss_records = [r for r in self.assert_valid_candidates(result)
                           if "rss" in r["sources"]]
            self.assertTrue(rss_records)
            for record in rss_records:
                self.assertEqual(record["date_hint"]["precision"], "exact")
                self.assertEqual(record["channel_hint"], "Pivot to AI")

    def test_rss_failed_when_feed_unreadable(self):
        with tempfile.TemporaryDirectory() as tmp:
            channels = write_temp(
                tmp, "channels.txt", "UC9rJrMVgcXTfa8xuMnbhAEA ai\n")
            result = run_find(["--job", str(JOB), "--channels", str(channels),
                               "--rss-base", str(Path(tmp) / "missing-rss")])
            self.assertEqual(result.returncode, 0, result.stderr)
            summary = summaries(result)["rss"]
            self.assertEqual(summary["status"], "failed")
            self.assertTrue(summary["note"])


class TestFailurePaths(FindTestBase):
    def test_all_sources_zero_exits_4_with_summaries(self):
        with tempfile.TemporaryDirectory() as tmp:
            job = job_with_queries(tmp, ["no fixture alpha", "no fixture beta",
                                         "no fixture gamma"])
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, common.EXIT_TOTAL_SOURCE_FAILURE,
                             result.stderr)
            self.assertEqual(result.stdout.strip(), "")
            by_source = summaries(result)
            self.assertEqual(set(by_source), set(common.SOURCES))
            self.assertEqual(by_source["ytdlp"]["status"], "failed")
            self.assertEqual(by_source["rss"]["status"], "skipped")

    def test_invalid_job_exits_2_before_any_ytdlp_call(self):
        with tempfile.TemporaryDirectory() as tmp:
            job = job_with_queries(tmp, ["only one", "only two"])
            log = Path(tmp) / "calls.jsonl"
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)],
                              extra_env={"STUB_LOG": str(log)})
            self.assertEqual(result.returncode, common.EXIT_USAGE)
            self.assertFalse(log.exists(), "yt-dlp must not run before job validation")
            self.assertIn("queries", result.stderr)

    def test_missing_job_file_exits_2(self):
        result = run_find(["--job", "/nonexistent/job.json",
                           "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, common.EXIT_USAGE)

    def test_missing_hits_file_exits_2_before_any_ytdlp_call(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "calls.jsonl"
            result = run_find(["--job", str(JOB),
                               "--page-hits", str(Path(tmp) / "nope.txt"),
                               "--channels", str(CHANNELS)],
                              extra_env={"STUB_LOG": str(log)})
            self.assertEqual(result.returncode, common.EXIT_USAGE)
            self.assertFalse(log.exists(), "yt-dlp must not run before input validation")

    def test_window_after_too_early_for_margin_exits_2(self):
        with tempfile.TemporaryDirectory() as tmp:
            job = Path(tmp) / "job.json"
            job.write_text(json.dumps({
                "topic": "ai topic",
                "queries": ["q one", "q two", "q three"],
                "window": {"after": "0001-01-01", "before": "2026-11-16"},
                "max_per_query": 5}), encoding="utf-8")
            result = run_find(["--job", str(job), "--channels", str(CHANNELS)])
            self.assertEqual(result.returncode, common.EXIT_USAGE, result.stderr)
            self.assertIn("after", result.stderr)
            self.assertNotIn("Traceback", result.stderr)

    def test_ytdlp_passes_js_runtime_flag(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "calls.jsonl"
            result = run_find(["--job", str(JOB), "--channels", str(CHANNELS)],
                              extra_env={"STUB_LOG": str(log),
                                         "YT_DLP_JS_RUNTIME": "node:/usr/bin/node"})
            self.assertEqual(result.returncode, 0, result.stderr)
            calls = jsonl(log.read_text(encoding="utf-8"))
            self.assertEqual(len(calls), 3)
            for argv in calls:
                self.assertIn("--js-runtimes", argv)
                self.assertIn("node:/usr/bin/node", argv)
                self.assertIn("--flat-playlist", argv)
                self.assertTrue(any(a.startswith("ytsearchdate40:")
                                    for a in argv), argv)


class TestSourceSummaryQueries(FindTestBase):
    def test_page_and_web_queries_count_consumed_hit_entries(self):
        result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                           "--web-hits", str(WEB), "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        by_source = summaries(result)
        self.assertEqual(by_source["page"]["queries"], 2)
        self.assertEqual(by_source["web"]["queries"], 1)

    def test_all_lines_queries_counts_every_consumed_hit(self):
        result = run_find(["--job", str(JOB), "--page-hits", str(ALL_LINES),
                           "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(summaries(result)["page"]["queries"], 6)

    def test_not_provided_queries_stay_zero(self):
        result = run_find(["--job", str(JOB), "--channels", str(CHANNELS)])
        self.assertEqual(result.returncode, 0, result.stderr)
        by_source = summaries(result)
        self.assertEqual(by_source["page"]["queries"], 0)
        self.assertEqual(by_source["web"]["queries"], 0)


class TestRssBaseValidation(FindTestBase):
    def _run_with_base(self, tmp, base):
        channels = write_temp(tmp, "channels.txt",
                              "UC9rJrMVgcXTfa8xuMnbhAEA ai\n")
        return run_find(["--job", str(JOB), "--channels", str(channels),
                         "--rss-base", base])

    def test_malformed_rss_base_is_a_usage_error_not_a_traceback(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = self._run_with_base(tmp, "http://[::1")
            self.assertEqual(result.returncode, common.EXIT_USAGE, result.stderr)
            self.assertIn("--rss-base", result.stderr)
            self.assertNotIn("Traceback", result.stderr)

    def test_rss_base_without_a_host_is_a_usage_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = self._run_with_base(tmp, "http://")
            self.assertEqual(result.returncode, common.EXIT_USAGE, result.stderr)
            self.assertIn("--rss-base", result.stderr)

    def test_unsupported_rss_base_scheme_is_a_usage_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = self._run_with_base(tmp, "ftp://example.com/feed")
            self.assertEqual(result.returncode, common.EXIT_USAGE, result.stderr)
            self.assertIn("unsupported scheme", result.stderr)


if __name__ == "__main__":
    unittest.main()



# ---- Data API discovery (design §4, §9.2) ---------------------------------
#
# The collectors live in ``scripts/yt_find.py``, which the import allowlist in
# ``tests/check_rules.py`` does not admit for tests. Each test drives a tiny
# generated probe process that imports yt_find, replaces ``dataapi.get_json``
# with a directive-driven fake, and prints the collector result as JSON. All
# HTTP is still a mocked seam; nothing opens a socket.

PROBE = r'''
import json
import os
import sys

sys.path.insert(0, os.environ["FIND_SCRIPTS"])
import dataapi
import yt_find

spec = json.loads(sys.argv[1])
calls = []
transport_calls = [0]
real_get_json = dataapi.get_json


def fake(path, params, auth, **kwargs):
    calls.append({"path": path, "params": dict(params)})
    ledger = kwargs.get("ledger")
    endpoint = dataapi._endpoint_name(path)
    for rule in spec.get("rules", []):
        if rule.get("path", path) != path:
            continue
        if all(params.get(key) == value for key, value in rule.get("match", {}).items()):
            if "error" in rule:
                if ledger is not None and rule["error"][1] != "missing_credentials":
                    ledger.record_error(endpoint)
                raise dataapi.DataApiError(*rule["error"])
            if ledger is not None:
                ledger.record(endpoint)
            return rule["body"]
    if ledger is not None:
        ledger.record(endpoint)
    return {"items": []}


dataapi.get_json = fake

if spec["probe"] == "parser":
    parser = yt_find.build_parser()
    print(json.dumps({
        "dests": sorted({a.dest for a in parser._actions} - {"help"}),
        "expected": sorted(yt_find.common.CLI_OPTIONS["yt_find"])}))
    raise SystemExit(0)

if spec["probe"] == "predates":
    import datetime as _datetime
    print(json.dumps({"result": yt_find._page_predates_window(
        spec["items"], _datetime.date.fromisoformat(spec["cutoff"]))}))
    raise SystemExit(0)

if spec["probe"] == "merge":
    store, order = {}, []
    yt_find.merge_candidate(store, order, yt_find._candidate(
        "MERGEVID001", "ytdlp", title="yt-dlp title", views=10))
    yt_find.merge_candidate(store, order, yt_find._candidate(
        "MERGEVID001", "dataapi", title="dataapi title", channel="Data Chan",
        date_hint=yt_find.common.make_date_hint("2026-11-10", "exact", "dataapi")))
    print(json.dumps(store["MERGEVID001"]))
    raise SystemExit(0)

if spec["probe"] == "quota_finish":
    order = []
    real_write = dataapi.QuotaLedger.write
    real_emit = dataapi.emit_dataapi_quota_event

    def recording_write(self, path, phase):
        order.append("write")
        return real_write(self, path, phase)

    def recording_emit(phase, ledger):
        order.append("emit")
        return real_emit(phase, ledger)

    dataapi.QuotaLedger.write = recording_write
    dataapi.emit_dataapi_quota_event = recording_emit
    ledger = dataapi.QuotaLedger()
    ledger.record("search.list")
    yt_find._finish_quota(spec["want"], spec.get("quota_out"), ledger)
    print(json.dumps({"order": order}))
    raise SystemExit(0)

warnings = []
ledger = dataapi.QuotaLedger()
job = yt_find.common.parse_job(spec["job"])
if "job_queries" in spec:
    job["queries"] = spec["job_queries"]
auth = spec.get("auth", {"kind": "key", "value": "k"})

if spec["probe"] == "search_transport":
    responses = list(spec["responses"])

    def transport(request, timeout):
        status, headers, body = responses.pop(0)
        transport_calls[0] += 1
        return status, headers, body

    def delegating(path, params, auth, **kwargs):
        return real_get_json(path, params, auth, transport=transport,
                             sleep=lambda _seconds: None, **kwargs)

    dataapi.get_json = delegating
    candidates, summary = yt_find.collect_dataapi_search(job, auth, warnings, ledger)
    print(json.dumps({"candidates": candidates, "summary": summary,
                      "warnings": warnings,
                      "transport_calls": transport_calls[0],
                      "ledger": ledger.snapshot("find")}))
    raise SystemExit(0)

if spec["probe"] == "search":
    candidates, summary = yt_find.collect_dataapi_search(
        job, auth, warnings, ledger)
else:
    candidates, summary = yt_find.collect_dataapi_channels(
        spec["channels"], job, auth, warnings, ledger)
print(json.dumps({"candidates": candidates, "summary": summary,
                  "warnings": warnings, "calls": calls,
                  "ledger": ledger.snapshot("find")}))
'''


def make_job(**overrides):
    base = {"topic": "ai topic", "queries": ["q one", "q two", "q three"],
            "window": {"after": "2026-11-02", "before": "2026-11-16"},
            "max_per_query": 5}
    base.update(overrides)
    return base


def search_item(video_id, *, title="Search hit", published="2026-11-10T00:00:00Z"):
    return {"id": {"kind": "youtube#video", "videoId": video_id},
            "snippet": {"title": title, "channelTitle": "Chan",
                        "publishedAt": published}}


def playlist_item(video_id, *, title="Channel hit",
                  published="2026-11-06T00:00:00Z", description=""):
    return {"snippet": {"title": title, "channelTitle": "Chan",
                        "description": description},
            "contentDetails": {"videoId": video_id, "videoPublishedAt": published}}


def run_probe(spec, extra_env=None):
    env = dict(os.environ)
    for key in DATAAPI_ENV:
        env.pop(key, None)
    env["SAVE_YT_CONFIG"] = tempfile.mkdtemp(prefix="find-oauth-")
    env["FIND_SCRIPTS"] = str(SCRIPTS)
    env.setdefault("XDG_CACHE_HOME", tempfile.mkdtemp(prefix="find-cache-"))
    env.update(extra_env or {})
    handle = tempfile.NamedTemporaryFile("w", suffix=".py", delete=False,
                                         encoding="utf-8")
    handle.write(PROBE)
    handle.close()
    try:
        completed = subprocess.run([sys.executable, handle.name, json.dumps(spec)],
                                   capture_output=True, text=True, env=env,
                                   timeout=180)
    finally:
        os.unlink(handle.name)
    if completed.returncode != 0:
        raise AssertionError(completed.stderr)
    return json.loads(completed.stdout)


CHANNEL = "UCabcdefghijklmnopqrstuv"


def channel_spec(rules, *, probe="channels", channels=None):
    return {"probe": probe, "job": make_job(),
            "channels": channels or [{"channel_id": CHANNEL, "tags": ["ai"]}],
            "rules": rules}


class TestCliSurface(FindTestBase):
    def test_parser_dests_match_contract(self):
        result = run_probe({"probe": "parser"})
        self.assertEqual(result["dests"], result["expected"])
        self.assertEqual(set(result["dests"]),
                         set(common.CLI_OPTIONS["yt_find"]))


class TestEmissionMatrix(FindTestBase):
    def _run(self, extra):
        with tempfile.TemporaryDirectory() as tmp:
            summary_out = Path(tmp) / "sources.json"
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--channels", str(CHANNELS),
                               "--summary-out", str(summary_out), *extra])
            self.assertEqual(result.returncode, 0, result.stderr)
            written = json.loads(summary_out.read_text(encoding="utf-8"))
            self.assertEqual(len(written), len(common.SOURCES))
            self.assertEqual([row["source"] for row in written],
                             list(common.SOURCES))
            return result, summaries(result)

    def test_opt_out_marks_dataapi_not_provided(self):
        _result, by_source = self._run(["--no-dataapi", "--no-dataapi-channels"])
        self.assertEqual(by_source["dataapi"]["status"], "not_provided")
        self.assertEqual(by_source["dataapi"]["note"], "dataapi not requested")
        self.assertEqual(by_source["dataapi"]["candidates"], 0)

    def test_feature_flags_default_on(self):
        with tempfile.TemporaryDirectory() as tmp:
            summary_out = Path(tmp) / "sources.json"
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--channels", str(CHANNELS),
                               "--summary-out", str(summary_out)],
                              allow_defaults=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            by_source = summaries(result)
        self.assertNotEqual(by_source["dataapi"]["status"], "not_provided")
        self.assertEqual(by_source["rss"]["status"], "skipped")
        self.assertEqual(by_source["rss"]["note"], "replaced by --dataapi-channels")

    def test_dataapi_without_credentials_is_skipped_with_remedy(self):
        _result, by_source = self._run(["--dataapi"])
        self.assertEqual(by_source["dataapi"]["status"], "skipped")
        self.assertIn("VIDEO_SEARCH_DATAAPI_KEY", by_source["dataapi"]["note"])
        self.assertEqual(by_source["ytdlp"]["status"], "ok")

    def test_dataapi_channels_replaces_rss(self):
        _result, by_source = self._run(["--dataapi-channels"])
        self.assertEqual(by_source["rss"]["status"], "skipped")
        self.assertEqual(by_source["rss"]["note"], "replaced by --dataapi-channels")
        self.assertEqual(by_source["dataapi"]["status"], "skipped")
        self.assertIn("no channel tags matched", by_source["dataapi"]["note"])

    def test_both_flags_emit_one_merged_dataapi_summary(self):
        result, by_source = self._run(["--dataapi", "--dataapi-channels"])
        self.assertEqual(len([row for row in summaries(result).values()
                              if row["source"] == "dataapi"]), 1)
        self.assertEqual(by_source["rss"]["status"], "skipped")
        self.assertIn("no channel tags matched", by_source["dataapi"]["note"])

    def test_no_ytdlp_skips_ytdlp_and_never_runs_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            log = Path(tmp) / "calls.jsonl"
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--channels", str(CHANNELS), "--no-ytdlp"],
                              extra_env={"STUB_LOG": str(log)})
            self.assertEqual(result.returncode, 0, result.stderr)
            by_source = summaries(result)
            self.assertEqual(by_source["ytdlp"]["status"], "skipped")
            self.assertEqual(by_source["ytdlp"]["note"], "disabled by --no-ytdlp")
            self.assertFalse(log.exists(), "yt-dlp must not run under --no-ytdlp")
            self.assertEqual(set(by_source), set(common.SOURCES))


class TestDataApiSearchCollector(FindTestBase):
    def _collect(self, rules, **job):
        spec = {"probe": "search", "job": make_job(**job), "rules": rules}
        return run_probe(spec)

    def test_pagination_uses_remaining_max_results_and_stops(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q one", "pageToken": None},
             "body": {"items": [search_item("SEARCH00001"),
                                search_item("SEARCH00002")],
                      "nextPageToken": "page2"}},
            {"path": "search", "match": {"q": "q one", "pageToken": "page2"},
             "body": {"items": [search_item("SEARCH00003"),
                                search_item("SEARCH00004"),
                                search_item("SEARCH00005")]}},
        ], max_per_query=5)
        self.assertEqual([c["id"] for c in result["candidates"]],
                         ["SEARCH00001", "SEARCH00002", "SEARCH00003",
                          "SEARCH00004", "SEARCH00005"])
        self.assertEqual(result["summary"]["status"], "ok")
        calls = [call["params"] for call in result["calls"] if call["path"] == "search"]
        self.assertEqual(calls[0]["maxResults"], 5)
        self.assertEqual(calls[1]["maxResults"], 3)
        self.assertEqual(calls[1]["pageToken"], "page2")
        for params in calls:
            self.assertEqual(params["type"], "video")
            self.assertEqual(params["order"], "date")
            self.assertEqual(params["publishedAfter"], "2026-11-02T00:00:00Z")
            self.assertEqual(params["publishedBefore"], "2026-11-17T00:00:00Z")
        self.assertEqual(result["ledger"]["buckets"]["search"]["calls"], 4)

    def test_max_results_caps_at_fifty_then_remainder(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q one", "pageToken": None},
             "body": {"items": [search_item(f"BULK{index:07d}")
                                for index in range(50)],
                      "nextPageToken": "more"}},
            {"path": "search", "match": {"q": "q one", "pageToken": "more"},
             "body": {"items": [search_item("BULKREMAIND")]}},
        ], max_per_query=51)
        calls = [call["params"] for call in result["calls"] if call["path"] == "search"]
        self.assertEqual(calls[0]["maxResults"], 50)
        self.assertEqual(calls[1]["maxResults"], 1)
        self.assertEqual(result["summary"]["candidates"], 51)

    def test_non_video_items_are_skipped_and_warned(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q one"},
             "body": {"items": [
                 {"id": {"kind": "youtube#channel", "channelId": "UC" + "a" * 22}},
                 {"id": {"kind": "youtube#video"}},
                 search_item("SEARCH00009")]}},
        ])
        self.assertEqual([c["id"] for c in result["candidates"]], ["SEARCH00009"])
        self.assertEqual(result["summary"]["status"], "ok")
        self.assertTrue(any("non-video" in warning for warning in result["warnings"]))

    def test_first_call_auth_error_is_skipped_and_stops(self):
        result = self._collect([
            {"path": "search", "error": [403, "keyInvalid", "bad key"]},
        ])
        self.assertEqual(result["candidates"], [])
        self.assertEqual(result["summary"]["status"], "skipped")
        self.assertIn("VIDEO_SEARCH_DATAAPI_KEY", result["summary"]["note"])
        self.assertEqual(len(result["calls"]), 1,
                         "no further queries after terminal auth error")

    def test_partial_failure_is_degraded(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q two"},
             "error": [500, "backendError", "boom"]},
            {"path": "search", "match": {"q": "q one"},
             "body": {"items": [search_item("SEARCH00010")]}},
            {"path": "search", "match": {"q": "q three"},
             "body": {"items": [search_item("SEARCH00011")]}},
        ])
        self.assertEqual(result["summary"]["status"], "degraded")
        self.assertIn("q two", result["summary"]["note"])

    def test_all_queries_failing_is_failed(self):
        result = self._collect([
            {"path": "search", "error": [500, "backendError", "boom"]},
        ])
        self.assertEqual(result["summary"]["status"], "failed")

    def test_zero_items_is_ok(self):
        result = self._collect([])
        self.assertEqual(result["candidates"], [])
        self.assertEqual(result["summary"]["status"], "ok")

    def test_repeated_page_token_marks_degraded(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q one", "pageToken": None},
             "body": {"items": [search_item("SEARCH00001")],
                      "nextPageToken": "p2"}},
            {"path": "search", "match": {"q": "q one", "pageToken": "p2"},
             "body": {"items": [search_item("SEARCH00002")],
                      "nextPageToken": "p2"}},
        ], max_per_query=10)
        self.assertEqual([c["id"] for c in result["candidates"]],
                         ["SEARCH00001", "SEARCH00002"])
        self.assertEqual(result["summary"]["status"], "degraded")
        self.assertIn("q one: repeated page token", result["summary"]["note"])

    def test_real_get_json_retry_accounts_ledger_through_search_path(self):
        # The find collector must pass its ledger into the real get_json and
        # must not double-count: 429 -> 200 is 2 attempts, 1 retry, 2 units.
        body = json.dumps({"items": [search_item("RETRYVID001")]})
        result = run_probe({
            "probe": "search_transport",
            "job": make_job(),
            "job_queries": ["q one"],
            "responses": [[429, {}, ""], [200, {}, body]],
        })
        self.assertEqual([c["id"] for c in result["candidates"]], ["RETRYVID001"])
        self.assertEqual(result["transport_calls"], 2)
        ledger = result["ledger"]
        self.assertEqual(ledger["buckets"]["search"]["calls"], 2)
        self.assertEqual(ledger["endpoints"]["search.list"]["calls"], 2)
        self.assertEqual(ledger["endpoints"]["search.list"]["units"], 2)
        self.assertEqual(ledger["endpoints"]["search.list"]["errors"], 0)
        self.assertEqual(ledger["attempts"], 2)
        self.assertEqual(ledger["retries"], 1)

    def test_terminal_quota_stops_remaining_queries(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q one"},
             "error": [403, "quotaExceeded", "quota exhausted"]},
        ])
        search_calls = [call for call in result["calls"] if call["path"] == "search"]
        self.assertEqual(len(search_calls), 1,
                         "no further query may be issued after terminal quota")
        self.assertEqual(search_calls[0]["params"]["q"], "q one")
        self.assertEqual(result["summary"]["status"], "failed")
        self.assertIn("q two: skipped after terminal quota", result["summary"]["note"])
        self.assertEqual(result["ledger"]["endpoints"]["search.list"]["errors"], 1)
        self.assertEqual(result["ledger"]["buckets"]["search"]["calls"], 1)

    def test_terminal_quota_on_page_two_stops_pagination_and_queries(self):
        result = run_probe({
            "probe": "search",
            "job": make_job(max_per_query=5),
            "job_queries": ["q one", "q two"],
            "rules": [
                {"path": "search", "match": {"q": "q one", "pageToken": None},
                 "body": {"items": [search_item("SEARCH00020")],
                          "nextPageToken": "p2"}},
                {"path": "search", "match": {"q": "q one", "pageToken": "p2"},
                 "error": [403, "quotaExceeded", "quota exhausted"]},
            ],
        })
        pages = [call["params"].get("pageToken")
                 for call in result["calls"] if call["path"] == "search"]
        self.assertEqual(pages, [None, "p2"])
        self.assertEqual(len(pages), 2, "no page 3 and no second query")
        self.assertIn("q two: skipped after terminal quota", result["summary"]["note"])
        self.assertEqual(result["ledger"]["endpoints"]["search.list"]["calls"], 2)

    def test_daily_limit_exceeded_is_terminal_quota(self):
        result = self._collect([
            {"path": "search", "match": {"q": "q one"},
             "error": [403, "dailyLimitExceeded", "daily limit"]},
        ])
        self.assertEqual(len([c for c in result["calls"] if c["path"] == "search"]), 1)
        self.assertEqual(result["summary"]["status"], "failed")


class TestDataApiChannelCollector(FindTestBase):
    def test_channel_uploads_map_date_from_content_details_and_write_cache(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = run_probe(channel_spec([
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": [
                     playlist_item("CHANVID0001", title="ai channel hit",
                                   published="2026-11-06T00:00:00Z"),
                     playlist_item("PLACEHOLD01", title="Private video",
                                   description="ai"),
                     playlist_item("NOVIDDATE01", title="ai no date",
                                   published=None),
                     playlist_item("OFFTOPIC001", title="unrelated cooking",
                                   description="kitchen")]}},
            ]), extra_env={"XDG_CACHE_HOME": tmp})
            self.assertEqual([record["id"] for record in result["candidates"]],
                             ["CHANVID0001"])
            record = result["candidates"][0]
            self.assertEqual(record["date_hint"]["value"], "2026-11-06")
            self.assertEqual(record["date_hint"]["source"], "dataapi")
            self.assertEqual(record["sources"], ["dataapi"])
            self.assertIsNone(record["views_hint"])
            self.assertEqual(result["summary"]["status"], "ok")
            self.assertEqual(result["summary"]["queries"], 0)
            paths = [call["path"] for call in result["calls"]]
            self.assertEqual(paths, ["channels", "playlistItems"])
            playlist_params = result["calls"][1]["params"]
            self.assertEqual(playlist_params["maxResults"], 50)
            self.assertNotIn("pageToken", playlist_params)
            cache = json.loads((Path(tmp) / "video-search" / "uploads.json")
                               .read_text(encoding="utf-8"))
            self.assertEqual(cache[CHANNEL], "UUuploads")
            self.assertEqual(result["ledger"]["buckets"]["main"]["units"], 2)

    def test_no_publish_time_early_stop_scans_all_pages(self):
        result = run_probe(channel_spec([
            {"path": "channels", "body": {"items": [
                {"id": CHANNEL, "contentDetails": {
                    "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
            {"path": "playlistItems", "match": {"pageToken": None},
             "body": {"items": [playlist_item(
                 "OLDVIDEO001", title="ai old", published="2020-01-01T00:00:00Z")],
                 "nextPageToken": "p2"}},
            {"path": "playlistItems", "match": {"pageToken": "p2"},
             "body": {"items": [playlist_item(
                 "NEWVIDEO001", title="ai new", published="2026-11-10T00:00:00Z")]}},
        ]))
        self.assertEqual([record["id"] for record in result["candidates"]],
                         ["OLDVIDEO001", "NEWVIDEO001"])
        self.assertEqual(len([call for call in result["calls"]
                              if call["path"] == "playlistItems"]), 2)
        self.assertEqual(result["summary"]["status"], "ok")

    def test_two_full_old_pages_stop_before_older_pages(self):
        page_one = [playlist_item(f"OLD{i:08d}", title="ai old",
                                  published="2026-09-01T00:00:00Z")
                    for i in range(50)]
        page_two = [playlist_item(f"OLD{i:08d}", title="ai old",
                                  published="2026-09-01T00:00:00Z")
                    for i in range(100, 150)]
        result = run_probe({
            "probe": "channels", "job": make_job(),
            "channels": [{"channel_id": CHANNEL, "tags": ["ai"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": page_one, "nextPageToken": "p2"}},
                {"path": "playlistItems", "match": {"pageToken": "p2"},
                 "body": {"items": page_two, "nextPageToken": "p3"}},
            ]})
        playlist_calls = [call for call in result["calls"]
                          if call["path"] == "playlistItems"]
        self.assertEqual(len(playlist_calls), 2,
                         "two consecutive pre-window pages must stop pagination")
        ids = {record["id"] for record in result["candidates"]}
        self.assertIn("OLD00000000", ids)
        self.assertIn("OLD00000100", ids)
        self.assertEqual(len(result["candidates"]), 100,
                         "videos on the stopped pages must still be emitted")
        self.assertEqual(result["summary"]["status"], "ok")

    def test_newer_page_boundary_disables_the_two_page_stop(self):
        page_one = [playlist_item(f"OLD{i:08d}", title="ai old",
                                  published="2026-09-01T00:00:00Z")
                    for i in range(50)]
        page_two = [playlist_item("BNDLATE00001", title="ai old",
                                  published="2026-09-20T00:00:00Z")]
        page_two += [playlist_item(f"BND{i:08d}", title="ai old",
                                   published="2026-09-01T00:00:00Z")
                     for i in range(1, 50)]
        result = run_probe({
            "probe": "channels", "job": make_job(),
            "channels": [{"channel_id": CHANNEL, "tags": ["ai"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": page_one, "nextPageToken": "p2"}},
                {"path": "playlistItems", "match": {"pageToken": "p2"},
                 "body": {"items": page_two, "nextPageToken": "p3"}},
                {"path": "playlistItems", "match": {"pageToken": "p3"},
                 "body": {"items": [playlist_item(
                     "RECENT00001", title="ai recent",
                     published="2026-11-10T00:00:00Z")]}},
            ]})
        playlist_calls = [call for call in result["calls"]
                          if call["path"] == "playlistItems"]
        self.assertEqual(len(playlist_calls), 3,
                         "a newer page boundary must not count as consecutive")
        self.assertIn("RECENT00001",
                      {record["id"] for record in result["candidates"]})

    def test_one_old_page_does_not_stop_before_a_recent_page(self):
        old_items = [playlist_item(f"OLD{i:08d}", title="ai old",
                                   published="2026-09-01T00:00:00Z")
                     for i in range(50)]
        recent_items = [playlist_item(f"NEW{i:08d}", title="ai recent",
                                      published="2026-11-10T00:00:00Z")
                        for i in range(50)]
        result = run_probe({
            "probe": "channels", "job": make_job(),
            "channels": [{"channel_id": CHANNEL, "tags": ["ai"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": old_items, "nextPageToken": "p2"}},
                {"path": "playlistItems", "match": {"pageToken": "p2"},
                 "body": {"items": recent_items}},
            ]})
        playlist_calls = [call for call in result["calls"]
                          if call["path"] == "playlistItems"]
        self.assertEqual(len(playlist_calls), 2,
                         "one pre-window page must not stop before a newer page")
        self.assertIn("NEW00000000",
                      {record["id"] for record in result["candidates"]})

    def test_full_page_with_recent_item_does_not_stop(self):
        items = [playlist_item(f"OLD{i:08d}", title="ai old",
                               published="2026-09-01T00:00:00Z") for i in range(49)]
        items.append(playlist_item("RECENT00001", title="ai recent",
                                   published="2026-11-10T00:00:00Z"))
        result = run_probe({
            "probe": "channels", "job": make_job(),
            "channels": [{"channel_id": CHANNEL, "tags": ["ai"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": items, "nextPageToken": "p2"}},
                {"path": "playlistItems", "match": {"pageToken": "p2"},
                 "body": {"items": [playlist_item(
                     "OLDER000001", title="ai older",
                     published="2026-10-01T00:00:00Z")]}},
            ]})
        playlist_calls = [call for call in result["calls"]
                          if call["path"] == "playlistItems"]
        self.assertEqual(len(playlist_calls), 2,
                         "an in-window item on the page must keep pagination going")

    def test_generic_tags_alone_do_not_select_channel(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="identity",
                            queries=["identity", "story", "psychology"]),
            "channels": [{"channel_id": CHANNEL,
                          "tags": ["story", "documentary", "psychology"]}],
            "rules": []})
        self.assertEqual(result["candidates"], [])
        self.assertEqual(result["summary"]["status"], "skipped")
        self.assertEqual(result["summary"]["note"], "no channel tags matched")
        self.assertEqual(result["calls"], [])

    def test_topic_generic_tag_still_selects_channel(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="psychology",
                            queries=["psychology", "identity", "story"]),
            "channels": [{"channel_id": CHANNEL, "tags": ["psychology"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": [playlist_item(
                     "PSYCHOLOGY1", title="psychology explained",
                     published="2026-11-10T00:00:00Z")]}},
            ]})
        self.assertEqual([record["id"] for record in result["candidates"]],
                         ["PSYCHOLOGY1"])
        self.assertEqual(result["summary"]["status"], "ok")

    def test_specific_tag_selects_channel_alongside_generic_tags(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="identity",
                            queries=["identity", "story", "psychology"]),
            "channels": [{"channel_id": CHANNEL,
                          "tags": ["story", "identity", "psychology"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": [playlist_item(
                     "IDENTITY001", title="identity explained",
                     published="2026-11-10T00:00:00Z")]}},
            ]})
        self.assertEqual([record["id"] for record in result["candidates"]],
                         ["IDENTITY001"])
        self.assertEqual(result["summary"]["status"], "ok")

    def test_news_tag_matches_folded_topic_term(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="news",
                            queries=["news", "breaking news", "news analysis"]),
            "channels": [{"channel_id": CHANNEL, "tags": ["news"]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": [playlist_item(
                     "NEWSVIDEO01", title="news explained",
                     published="2026-11-10T00:00:00Z")]}},
            ]})
        self.assertEqual([record["id"] for record in result["candidates"]],
                         ["NEWSVIDEO01"])
        self.assertEqual(result["summary"]["status"], "ok")

    def test_multi_generic_topic_does_not_exempt_the_cluster(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="case story",
                            queries=["case story", "true crime case",
                                     "story documentary"]),
            "channels": [{"channel_id": CHANNEL, "tags": ["case", "story"]}],
            "rules": []})
        self.assertEqual(result["candidates"], [])
        self.assertEqual(result["summary"]["status"], "skipped")
        self.assertEqual(result["calls"], [])

    def test_punctuation_tag_folds_like_job_terms(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="news",
                            queries=["news", "breaking news", "news analysis"]),
            "channels": [{"channel_id": CHANNEL, "tags": ["news."]}],
            "rules": [
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
                {"path": "playlistItems", "match": {"pageToken": None},
                 "body": {"items": [playlist_item(
                     "NEWSVIDEO01", title="news explained",
                     published="2026-11-10T00:00:00Z")]}},
            ]})
        self.assertEqual([record["id"] for record in result["candidates"]],
                         ["NEWSVIDEO01"])
        self.assertEqual(result["summary"]["status"], "ok")

    def test_generic_tag_inside_mixed_topic_does_not_exempt(self):
        result = run_probe({
            "probe": "channels",
            "job": make_job(topic="case study",
                            queries=["case study", "case interview", "consulting case"]),
            "channels": [{"channel_id": CHANNEL, "tags": ["case"]}],
            "rules": []})
        self.assertEqual(result["candidates"], [])
        self.assertEqual(result["summary"]["status"], "skipped")
        self.assertEqual(result["calls"], [])

    def test_repeated_playlist_token_marks_degraded(self):
        item = playlist_item("CHANVID0001", title="ai hit",
                             published="2026-11-06T00:00:00Z")
        result = run_probe(channel_spec([
            {"path": "channels", "body": {"items": [
                {"id": CHANNEL, "contentDetails": {
                    "relatedPlaylists": {"uploads": "UUuploads"}}}]}},
            {"path": "playlistItems", "match": {"pageToken": None},
             "body": {"items": [item], "nextPageToken": "p2"}},
            {"path": "playlistItems", "match": {"pageToken": "p2"},
             "body": {"items": [item], "nextPageToken": "p2"}},
        ]))
        self.assertEqual(result["summary"]["status"], "degraded")

    def test_no_channel_tags_matched_is_skipped(self):
        result = run_probe(channel_spec(
            [], channels=[{"channel_id": CHANNEL, "tags": ["rust"]}]))
        self.assertEqual(result["candidates"], [])
        self.assertEqual(result["summary"]["status"], "skipped")
        self.assertEqual(result["summary"]["note"], "no channel tags matched")
        self.assertEqual(result["calls"], [])

    def test_playlist_404_invalidates_cached_uploads(self):
        with tempfile.TemporaryDirectory() as tmp:
            cache_dir = Path(tmp) / "video-search"
            cache_dir.mkdir(parents=True)
            cache_path = cache_dir / "uploads.json"
            cache_path.write_text(json.dumps({CHANNEL: "UUuploads"}),
                                  encoding="utf-8")
            result = run_probe(channel_spec([
                {"path": "playlistItems",
                 "error": [404, "playlistNotFound", "gone"]},
            ]), extra_env={"XDG_CACHE_HOME": tmp})
            self.assertEqual(result["candidates"], [])
            self.assertEqual(result["summary"]["status"], "failed")
            cache = json.loads(cache_path.read_text(encoding="utf-8"))
            self.assertNotIn(CHANNEL, cache)
            self.assertFalse((cache_dir / "uploads.json.tmp").exists())

    def test_empty_uploads_entry_is_not_cached(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = run_probe(channel_spec([
                {"path": "channels", "body": {"items": [
                    {"id": CHANNEL, "contentDetails": {
                        "relatedPlaylists": {"uploads": ""}}}]}},
            ]), extra_env={"XDG_CACHE_HOME": tmp})
            self.assertEqual(result["candidates"], [])
            self.assertEqual(result["summary"]["status"], "failed")
            self.assertEqual([call["path"] for call in result["calls"]], ["channels"])
            cache_path = Path(tmp) / "video-search" / "uploads.json"
            if cache_path.exists():
                self.assertNotIn(CHANNEL,
                                 json.loads(cache_path.read_text(encoding="utf-8")))

    def test_terminal_quota_on_channels_list_stops_playlist_calls(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = run_probe(channel_spec([
                {"path": "channels", "error": [403, "quotaExceeded", "quota"]},
            ]), extra_env={"XDG_CACHE_HOME": tmp})
        self.assertEqual([call["path"] for call in result["calls"]], ["channels"],
                         "no playlistItems.list may be issued after quota")
        self.assertEqual(result["summary"]["status"], "failed")
        self.assertIn("after terminal quota", result["summary"]["note"])
        self.assertEqual(result["ledger"]["endpoints"]["channels.list"]["errors"], 1)


def _predating_items(published, count=50):
    return [{"contentDetails": {"videoPublishedAt": f"{published}T00:00:00Z"}}
            for _ in range(count)]


class TestPagePredatesWindow(FindTestBase):
    def _predates(self, items, cutoff):
        return run_probe({"probe": "predates", "items": items,
                          "cutoff": cutoff})["result"]

    def test_boundary_equal_to_cutoff_does_not_stop(self):
        self.assertFalse(self._predates(_predating_items("2026-10-30"), "2026-10-30"))

    def test_day_before_cutoff_stops(self):
        self.assertTrue(self._predates(_predating_items("2026-10-29"), "2026-10-30"))

    def test_partial_page_never_stops(self):
        self.assertFalse(self._predates(_predating_items("2026-09-01", 49),
                                        "2026-10-30"))

    def test_malformed_date_never_stops(self):
        items = _predating_items("2026-09-01")
        items[0]["contentDetails"]["videoPublishedAt"] = "0000-00-00T00:00:00Z"
        self.assertFalse(self._predates(items, "2026-10-30"))

    def test_mixed_valid_and_malformed_page_never_stops(self):
        items = _predating_items("2026-09-01")
        items[25]["contentDetails"]["videoPublishedAt"] = "0000-00-00T00:00:00Z"
        self.assertFalse(self._predates(items, "2026-10-30"))

    def test_out_of_order_page_never_stops(self):
        items = _predating_items("2026-09-01")
        items[25]["contentDetails"]["videoPublishedAt"] = "2026-09-20T00:00:00Z"
        self.assertFalse(self._predates(items, "2026-10-30"))


class TestDataApiFillOnlyMerge(FindTestBase):
    def test_dataapi_hints_fill_only_and_sources_append(self):
        record = run_probe({"probe": "merge"})
        self.assertEqual(record["title_hint"], "yt-dlp title")
        self.assertEqual(record["views_hint"], 10)
        self.assertEqual(record["channel_hint"], "Data Chan")
        self.assertEqual(record["date_hint"]["source"], "dataapi")
        self.assertEqual(record["sources"], ["ytdlp", "dataapi"])


class TestDataApiQuotaOut(FindTestBase):
    def test_quota_out_writes_find_ledger_and_emits_event_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            quota = Path(tmp) / "quota"
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--channels", str(CHANNELS), "--dataapi",
                               "--quota-out", str(quota)],
                              extra_env={"XDG_CACHE_HOME": tmp})
            self.assertEqual(result.returncode, 0, result.stderr)
            ledger_path = Path(f"{quota}.find.json")
            self.assertTrue(ledger_path.exists())
            ledger = json.loads(ledger_path.read_text(encoding="utf-8"))
            self.assertEqual(ledger["phase"], "find")
            self.assertIn("search", ledger["buckets"])
            self.assertIn("main", ledger["buckets"])
            self.assertIn("attempts", ledger)
            events = [json.loads(line) for line in result.stderr.splitlines()
                      if line.strip().startswith("{")
                      and json.loads(line).get("event") == "dataapi_quota"]
            self.assertEqual(len(events), 1)
            self.assertEqual(events[0]["phase"], "find")
            self.assertEqual(events[0]["search_calls"],
                             ledger["buckets"]["search"]["calls"])
            self.assertEqual(events[0]["units"], ledger["buckets"]["main"]["units"])

    def _events(self, result):
        return [json.loads(line) for line in result.stderr.splitlines()
                if line.strip().startswith("{")
                and json.loads(line).get("event") == "dataapi_quota"]

    def test_event_emitted_without_quota_out(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--channels", str(CHANNELS), "--dataapi"],
                              extra_env={"XDG_CACHE_HOME": tmp})
            self.assertEqual(result.returncode, 0, result.stderr)
            events = self._events(result)
            self.assertEqual(len(events), 1)
            self.assertEqual(events[0]["phase"], "find")

    def test_no_event_without_dataapi_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            quota = Path(tmp) / "quota"
            result = run_find(["--job", str(JOB), "--page-hits", str(PAGE),
                               "--channels", str(CHANNELS),
                               "--quota-out", str(quota)],
                              extra_env={"XDG_CACHE_HOME": tmp})
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self._events(result), [])
            self.assertTrue(Path(f"{quota}.find.json").exists())

    def test_phase_end_writes_ledger_before_emitting_event(self):
        with tempfile.TemporaryDirectory() as tmp:
            quota = str(Path(tmp) / "quota")
            result = run_probe({"probe": "quota_finish", "want": True,
                                "quota_out": quota})
            self.assertEqual(result["order"], ["write", "emit"])
            self.assertTrue(Path(f"{quota}.find.json").exists())

    def test_phase_end_emits_once_without_quota_out(self):
        result = run_probe({"probe": "quota_finish", "want": True,
                            "quota_out": None})
        self.assertEqual(result["order"], ["emit"])

    def test_phase_end_silent_without_dataapi_path(self):
        result = run_probe({"probe": "quota_finish", "want": False,
                            "quota_out": None})
        self.assertEqual(result["order"], [])


if __name__ == "__main__":
    unittest.main()
