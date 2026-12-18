"""Unit tests for scripts/common.py — every normative worked example from design §4/§5."""
import os
import re
import sys
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))

import common  # noqa: E402


class TestConstants(unittest.TestCase):
    def test_exit_codes(self):
        self.assertEqual(common.EXIT_OK, 0)
        self.assertEqual(common.EXIT_USAGE, 2)
        self.assertEqual(common.EXIT_ENV, 3)
        self.assertEqual(common.EXIT_TOTAL_SOURCE_FAILURE, 4)

    def test_sources_and_filters(self):
        self.assertEqual(common.SOURCES, ("ytdlp", "page", "rss", "web", "dataapi"))
        self.assertEqual(common.SP_FILTER_WEEK, "EgIIAw%3D%3D")
        self.assertEqual(common.SP_FILTER_MONTH, "EgIIBA%3D%3D")

    def test_stopwords_exact(self):
        expected = ("a an and are as at be by can do for from has have how i if in into "
                    "is it its me my new no not of on or our so than that the their this "
                    "to up us use using vs was we what when where which who why will with "
                    "you your").split()
        self.assertEqual(common.STOPWORDS, frozenset(expected))

    def test_throttle_patterns(self):
        for pattern in ("HTTP Error 429", "Too Many Requests",
                        "Sign in to confirm you", "confirm you're not a bot"):
            self.assertIn(pattern, common.THROTTLE_PATTERNS)

    def test_cli_options_surface(self):
        self.assertEqual(common.CLI_OPTIONS["yt_find"], frozenset(
            {"job", "web_hits", "page_hits", "channels", "summary_out", "rss_base",
             "dataapi", "dataapi_channels", "no_ytdlp", "quota_out"}))
        self.assertEqual(common.CLI_OPTIONS["yt_verify"], frozenset(
            {"input", "after", "before", "prefiltered_out", "no_prefilter", "jobs",
             "cache", "no_cache", "fetcher", "require_dataapi", "quota_out"}))
        self.assertEqual(common.CLI_OPTIONS["yt_rank"], frozenset(
            {"input", "job", "prefiltered", "sources", "min_duration", "min_term_hits",
             "age_damping", "channel_weight", "top", "format", "channels_out"}))
        self.assertEqual(common.CLI_OPTIONS["channels_merge"], frozenset({"channels", "input"}))


class TestRfc3339DayBounds(unittest.TestCase):
    def test_bounds_are_midnight_edges(self):
        self.assertEqual(common.rfc3339_day_bounds("2026-11-02", "2026-11-16"),
                         ("2026-11-02T00:00:00Z", "2026-11-17T00:00:00Z"))

    def test_exclusive_before_rolls_to_next_day(self):
        self.assertEqual(common.rfc3339_day_bounds("2026-11-16", "2026-11-16"),
                         ("2026-11-16T00:00:00Z", "2026-11-17T00:00:00Z"))

    def test_month_and_year_and_leap_rollovers(self):
        self.assertEqual(common.rfc3339_day_bounds("2026-11-01", "2026-11-30")[1],
                         "2026-12-01T00:00:00Z")
        self.assertEqual(common.rfc3339_day_bounds("2026-12-01", "2026-12-31")[1],
                         "2027-01-01T00:00:00Z")
        self.assertEqual(common.rfc3339_day_bounds("2028-02-01", "2028-02-28")[1],
                         "2028-02-29T00:00:00Z")

    def test_rejects_non_iso_date(self):
        for bad in ("2026-1-2", "2026-13-01", "2026-02-30", "last week", "", None):
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    common.rfc3339_day_bounds(bad, "2026-11-16")
                with self.assertRaises(ValueError):
                    common.rfc3339_day_bounds("2026-11-02", bad)

    def test_rejects_unordered_bounds(self):
        with self.assertRaises(ValueError):
            common.rfc3339_day_bounds("2026-11-20", "2026-11-16")


class TestChunked(unittest.TestCase):
    def test_empty_yields_nothing(self):
        self.assertEqual(list(common.chunked([], 50)), [])

    def test_exact_multiple_including_fifty_boundary(self):
        batches = list(common.chunked(range(100), 50))
        self.assertEqual(batches, [list(range(0, 50)), list(range(50, 100))])
        self.assertEqual([len(b) for b in batches], [50, 50])

    def test_remainder(self):
        self.assertEqual(list(common.chunked(range(5), 2)),
                         [[0, 1], [2, 3], [4]])

    def test_single_item_size(self):
        self.assertEqual(list(common.chunked("abc", 1)), [["a"], ["b"], ["c"]])

    def test_rejects_non_positive_size(self):
        for bad in (0, -1):
            with self.subTest(size=bad):
                with self.assertRaises(ValueError):
                    list(common.chunked([1, 2, 3], bad))


class TestRequirePython(unittest.TestCase):
    def test_current_python_is_allowed(self):
        self.assertIsNone(common.require_python())

    def test_old_python_is_rejected_without_override(self):
        with mock.patch.object(sys, "version_info", (3, 9, 0)), \
                mock.patch.dict(os.environ, {}, clear=False):
            os.environ.pop("VIDEO_SEARCH_ALLOW_PY", None)
            with self.assertRaises(SystemExit) as raised:
                common.require_python()
        self.assertEqual(raised.exception.code, common.EXIT_ENV)


class TestCacheDir(unittest.TestCase):
    def test_uses_xdg_cache_home(self):
        with mock.patch.dict(os.environ, {"XDG_CACHE_HOME": "/tmp/xdg-cache"}):
            self.assertEqual(common.cache_dir(), "/tmp/xdg-cache/video-search")

    def test_defaults_to_persistent_cache_root(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            self.assertEqual(common.cache_dir(), "/cache/video-search")


class TestParseJob(unittest.TestCase):
    def _job(self, **overrides):
        job = {
            "topic": "migrating legacy code with llms",
            "queries": ["q one", "q two", "q three"],
            "window": {"after": "2026-11-02", "before": "2026-11-16"},
            "max_per_query": 40,
        }
        job.update(overrides)
        return job

    def test_valid_job_default_max(self):
        job = self._job()
        del job["max_per_query"]
        parsed = common.parse_job(job)
        self.assertEqual(parsed["max_per_query"], 40)
        self.assertEqual(parsed["topic"], "migrating legacy code with llms")

    def test_strips_topic_and_queries(self):
        parsed = common.parse_job(self._job(topic=" x ", queries=[" a ", "b", "c"]))
        self.assertEqual(parsed["topic"], "x")
        self.assertEqual(parsed["queries"], ["a", "b", "c"])

    def test_rejects_fewer_than_three_queries(self):
        with self.assertRaises(ValueError):
            common.parse_job(self._job(queries=["only", "two"]))

    def test_rejects_duplicate_queries_case_insensitive(self):
        with self.assertRaises(ValueError):
            common.parse_job(self._job(queries=["alpha", "beta", "ALPHA"]))

    def test_rejects_relative_dates(self):
        with self.assertRaises(ValueError):
            common.parse_job(self._job(window={"after": "last week", "before": "2026-11-16"}))

    def test_rejects_after_after_before(self):
        with self.assertRaises(ValueError):
            common.parse_job(self._job(window={"after": "2026-11-20", "before": "2026-11-16"}))

    def test_rejects_unknown_top_level_key(self):
        with self.assertRaises(ValueError):
            common.parse_job(self._job(querys=["x"]))

    def test_rejects_out_of_range_max(self):
        for bad in (0, 201, "40", True):
            with self.assertRaises(ValueError):
                common.parse_job(self._job(max_per_query=bad))

    def test_rejects_empty_topic_and_query(self):
        with self.assertRaises(ValueError):
            common.parse_job(self._job(topic="   "))
        with self.assertRaises(ValueError):
            common.parse_job(self._job(queries=["a", " ", "c"]))


class TestNormalizeVideoId(unittest.TestCase):
    def test_all_url_forms(self):
        vid = "8JA8i0Cks6Y"
        forms = [
            vid,
            f"https://www.youtube.com/watch?v={vid}&t=10",
            f"https://m.youtube.com/watch?v={vid}",
            f"https://youtu.be/{vid}",
            f"https://www.youtube.com/shorts/{vid}",
            f"https://www.youtube.com/live/{vid}",
            f"https://www.youtube.com/embed/{vid}",
            f"youtube.com/watch?v={vid}",
        ]
        for form in forms:
            self.assertEqual(common.normalize_video_id(form), vid, form)

    def test_rejects_garbage(self):
        for bad in ("", "not a url", "https://example.com/watch?v=abc",
                    "https://youtu.be/short", None):
            self.assertIsNone(common.normalize_video_id(bad))


class TestParseViewsText(unittest.TestCase):
    def test_worked_cases(self):
        self.assertEqual(common.parse_views_text("1.2K views"), 1200)
        self.assertEqual(common.parse_views_text("3.4M views"), 3400000)
        self.assertEqual(common.parse_views_text("1,234 views"), 1234)
        self.assertEqual(common.parse_views_text("No views"), 0)

    def test_unknown_is_null(self):
        for text in ("", "watching now", None, "views"):
            self.assertIsNone(common.parse_views_text(text))


class TestMakeDateHint(unittest.TestCase):
    CAPTURED = "2026-11-17T12:00:00Z"

    def test_exact_and_day(self):
        hint = common.make_date_hint("2026-10-31", "day", "ytdlp")
        self.assertEqual(hint, {"value": "2026-10-31", "precision": "day", "source": "ytdlp",
                                "earliest": "2026-10-31", "latest": "2026-10-31"})

    def test_coarse_three_weeks(self):
        hint = common.make_date_hint("3 weeks ago", "coarse", "page", self.CAPTURED)
        self.assertEqual((hint["value"], hint["earliest"], hint["latest"]),
                         ("2026-10-27", "2026-10-20", "2026-11-03"))

    def test_coarse_two_months(self):
        hint = common.make_date_hint("2 months ago", "coarse", "page", self.CAPTURED)
        self.assertEqual((hint["value"], hint["earliest"], hint["latest"]),
                         ("2026-09-17", "2026-08-16", "2026-10-17"))

    def test_coarse_five_hours(self):
        hint = common.make_date_hint("5 hours ago", "coarse", "page", self.CAPTURED)
        self.assertEqual((hint["value"], hint["earliest"], hint["latest"]),
                         ("2026-11-17", "2026-11-16", "2026-11-17"))

    def test_coarse_streamed_prefix(self):
        hint = common.make_date_hint("Streamed 3 days ago", "coarse", "page", self.CAPTURED)
        self.assertEqual((hint["value"], hint["earliest"], hint["latest"]),
                         ("2026-11-14", "2026-11-13", "2026-11-15"))

    def test_compact_units_match_spelled_out(self):
        for compact, spelled in (("3w ago", "3 weeks ago"), ("1mo ago", "1 month ago"),
                                 ("16h ago", "16 hours ago"), ("5m ago", "5 minutes ago"),
                                 ("45s ago", "45 seconds ago"), ("2d ago", "2 days ago"),
                                 ("1y ago", "1 year ago")):
            with self.subTest(compact=compact):
                self.assertEqual(
                    common.make_date_hint(compact, "coarse", "page", self.CAPTURED),
                    common.make_date_hint(spelled, "coarse", "page", self.CAPTURED))

    def test_compact_minute_is_not_month(self):
        hint = common.make_date_hint("5m ago", "coarse", "page", self.CAPTURED)
        month = common.make_date_hint("5 months ago", "coarse", "page", self.CAPTURED)
        self.assertEqual((hint["value"], hint["earliest"], hint["latest"]),
                         ("2026-11-17", "2026-11-16", "2026-11-17"))
        self.assertNotEqual(hint["earliest"], month["earliest"])

    def test_compact_month_value(self):
        hint = common.make_date_hint("1mo ago", "coarse", "page", self.CAPTURED)
        self.assertEqual((hint["value"], hint["earliest"], hint["latest"]),
                         ("2026-10-17", "2026-09-16", "2026-11-17"))

    def test_compact_streamed_and_premiered_prefix(self):
        wanted = common.make_date_hint("2 weeks ago", "coarse", "page", self.CAPTURED)
        self.assertEqual(
            common.make_date_hint("Streamed 2w ago", "coarse", "page", self.CAPTURED),
            wanted)
        self.assertEqual(
            common.make_date_hint("Premiered 3d ago", "coarse", "page", self.CAPTURED),
            common.make_date_hint("3 days ago", "coarse", "page", self.CAPTURED))

    def test_compact_case_insensitive(self):
        self.assertEqual(
            common.make_date_hint("3W AGO", "coarse", "page", self.CAPTURED),
            common.make_date_hint("3 weeks ago", "coarse", "page", self.CAPTURED))

    def test_unparseable_is_null(self):
        self.assertIsNone(common.make_date_hint("long ago", "coarse", "page", self.CAPTURED))
        self.assertIsNone(common.make_date_hint("3 weeks ago", "coarse", "page", None))
        self.assertIsNone(common.make_date_hint("bad-date", "day", "ytdlp"))


class TestPrefilterDecision(unittest.TestCase):
    WINDOW = ("2026-11-02", "2026-11-16")

    def _decide(self, hint):
        return common.prefilter_decision(hint, *self.WINDOW)

    def test_null_hint_kept(self):
        self.assertEqual(self._decide(None), (True, None))

    def test_exact_before_window(self):
        hint = common.make_date_hint("2026-10-20", "exact", "ytdlp")
        self.assertEqual(self._decide(hint), (False, "hint_before_window"))

    def test_exact_inside_margin_kept(self):
        hint = common.make_date_hint("2026-10-31", "exact", "ytdlp")
        self.assertEqual(self._decide(hint), (True, None))

    def test_exact_after_window(self):
        hint = common.make_date_hint("2026-11-20", "exact", "ytdlp")
        self.assertEqual(self._decide(hint), (False, "hint_after_window"))

    def test_coarse_three_weeks_kept(self):
        hint = common.make_date_hint("3 weeks ago", "coarse", "page", "2026-11-17T12:00:00Z")
        self.assertEqual(self._decide(hint), (True, None))

    def test_coarse_two_months_dropped(self):
        hint = common.make_date_hint("2 months ago", "coarse", "page", "2026-11-17T12:00:00Z")
        self.assertEqual(self._decide(hint), (False, "hint_before_window"))


class TestClassifyKind(unittest.TestCase):
    def test_branches(self):
        self.assertEqual(common.classify_kind({"live_status": "is_upcoming"}), "upcoming")
        self.assertEqual(common.classify_kind({"live_status": "is_live"}), "live")
        self.assertEqual(common.classify_kind({"live_status": "post_live"}), "vod")
        self.assertEqual(common.classify_kind({"was_live": True}), "vod")
        self.assertEqual(common.classify_kind({"availability": "subscriber_only"}), "restricted")
        self.assertEqual(common.classify_kind({}), "video")

    def test_classification_order(self):
        record = {"live_status": "is_upcoming", "availability": "private"}
        self.assertEqual(common.classify_kind(record), "upcoming")


class TestExtractTerms(unittest.TestCase):
    def test_worked_examples(self):
        self.assertEqual(common.extract_terms("Migrating legacy code with LLMs."),
                         ["migrating", "legacy", "code", "llm"])
        self.assertEqual(common.extract_terms("C++ and C# on .NET 9"), ["c++", "c#", ".net"])
        self.assertEqual(common.extract_terms("Formal Methods: TLA+ vs Lean 4"),
                         ["formal", "method", "tla+", "lean"])
        self.assertEqual(common.extract_terms("AI is great"), ["ai", "great"])

    def test_ordered_unique(self):
        self.assertEqual(common.extract_terms("LLM llms LLM"), ["llm"])


class TestParseChannels(unittest.TestCase):
    TEXT = (
        "# leading comment\n"
        "\n"
        "UCabcdefghijklmnopqrstuv c# cpp  # Channel One — added 2026-11-17\n"
        "badline\n"
        "UC0000000000000000000000 rust # Channel Two\n"
    )

    def test_parses_valid_lines_with_warning(self):
        channels, warnings = common.parse_channels(self.TEXT)
        self.assertEqual(len(channels), 2)
        self.assertEqual(channels[0], {"channel_id": "UCabcdefghijklmnopqrstuv",
                                       "tags": ["c#", "cpp"]})
        self.assertEqual(channels[1]["tags"], ["rust"])
        self.assertEqual(len(warnings), 1)

    def test_reads_path(self):
        path = Path(__file__).resolve().parent / "fixtures" / "synthetic_channels.txt"
        channels, warnings = common.parse_channels(path)
        self.assertEqual(warnings, [])
        self.assertEqual(channels[0]["channel_id"], "UCabcdefghijklmnopqrstuv")


class TestSlugify(unittest.TestCase):
    def test_examples(self):
        self.assertEqual(common.slugify("Migrating Legacy Code: LLMs!"),
                         "migrating-legacy-code-llms")
        self.assertEqual(common.slugify("  --A  B--  "), "a-b")
        self.assertEqual(len(common.slugify("x" * 100)), 48)


class TestValidators(unittest.TestCase):
    def _candidate(self):
        return {
            "id": "8JA8i0Cks6Y",
            "url": "https://www.youtube.com/watch?v=8JA8i0Cks6Y",
            "title_hint": "Title",
            "channel_hint": None,
            "views_hint": 1200,
            "date_hint": None,
            "sources": ["page"],
        }

    def test_candidate_valid(self):
        self.assertEqual(common.validate_candidate_record(self._candidate()), [])

    def test_candidate_extra_key(self):
        record = self._candidate()
        record["bogus"] = 1
        self.assertTrue(common.validate_candidate_record(record))

    def test_candidate_bad_sources(self):
        record = self._candidate()
        record["sources"] = ["nope"]
        self.assertTrue(common.validate_candidate_record(record))

    def test_candidate_bad_id(self):
        record = self._candidate()
        record["id"] = "short"
        self.assertTrue(common.validate_candidate_record(record))

    def test_date_hint_and_prefiltered(self):
        hint = common.make_date_hint("2026-10-31", "day", "ytdlp")
        self.assertEqual(common.validate_date_hint(hint), [])
        rec = {"id": "8JA8i0Cks6Y", "date_hint": hint, "reason": "hint_before_window"}
        self.assertEqual(common.validate_prefiltered_record(rec), [])
        rec["reason"] = "bogus"
        self.assertTrue(common.validate_prefiltered_record(rec))

    def test_verified_and_error(self):
        verified = {
            "id": "8JA8i0Cks6Y", "title": "T", "channel": None, "channel_id": None,
            "upload_date": "20261110", "timestamp": 1762761600, "view_count": 5,
            "duration": 120, "description": "d", "kind": "video",
            "fetched_at": "2026-11-17T00:00:00Z", "sources": ["ytdlp"], "degraded": False,
        }
        self.assertEqual(common.validate_verified_record(verified), [])
        verified["kind"] = "bogus"
        self.assertTrue(common.validate_verified_record(verified))
        error = {"id": "8JA8i0Cks6Y", "error": "boom",
                 "fetched_at": "2026-11-17T00:00:00Z", "sources": ["ytdlp"]}
        self.assertEqual(common.validate_error_record(error), [])

    def test_source_summary(self):
        summary = {"source": "page", "queries": 3, "candidates": 7,
                   "status": "ok", "note": None}
        self.assertEqual(common.validate_source_summary(summary), [])
        summary["status"] = "weird"
        self.assertTrue(common.validate_source_summary(summary))

    def test_result_row_and_report(self):
        row = {
            "rank": 1, "id": "8JA8i0Cks6Y", "title": "T",
            "url": "https://www.youtube.com/watch?v=8JA8i0Cks6Y", "channel": None,
            "channel_id": None, "published": "2026-11-10", "views": 5,
            "views_per_day": 1.0, "score": 2.5, "duration_s": 120, "kind": "video",
            "description": "d", "sources": ["ytdlp"], "degraded": False,
            "fetched_at": "2026-11-17T00:00:00Z",
        }
        self.assertEqual(common.validate_result_row(row), [])
        report = {
            "job": {"topic": "t", "window": {"after": "2026-11-02", "before": "2026-11-16"},
                    "generated_from": ["candidates.jsonl"]},
            "params": {"min_duration": 60, "min_term_hits": 2, "age_damping": 2.0, "top": 8},
            "sources": [{"source": "ytdlp", "queries": 3, "candidates": 1,
                         "status": "ok", "note": None}],
            "results": [row],
            "footer": {"out_of_window": [], "unverifiable": [], "errors": [],
                       "excluded_kind": [], "too_short": [], "filtered_irrelevant": [],
                       "prefiltered": [], "below_top": 0},
        }
        self.assertEqual(common.validate_report(report), [])
        report["results"][0]["rank"] = "one"
        self.assertTrue(common.validate_report(report))


class TestMisc(unittest.TestCase):
    def test_utc_now_iso(self):
        now = common.utc_now_iso()
        self.assertRegex(now, r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")

    def test_resolve_ytdlp_env(self):
        old = os.environ.get("YT_DLP")
        os.environ["YT_DLP"] = "/tmp/fake.py"
        try:
            self.assertEqual(common.resolve_ytdlp(), [sys.executable, "/tmp/fake.py"])
        finally:
            if old is None:
                del os.environ["YT_DLP"]
            else:
                os.environ["YT_DLP"] = old

    def test_resolve_js_runtime_env(self):
        old = os.environ.get("YT_DLP_JS_RUNTIME")
        os.environ["YT_DLP_JS_RUNTIME"] = "node:/usr/bin/node"
        try:
            self.assertEqual(common.resolve_js_runtime(), "node:/usr/bin/node")
        finally:
            if old is None:
                del os.environ["YT_DLP_JS_RUNTIME"]
            else:
                os.environ["YT_DLP_JS_RUNTIME"] = old


if __name__ == "__main__":
    unittest.main()
