"""Schema + CLI-surface conformance for every script (design §5.1, §11 WP0 note).

The TestFind/TestVerify/TestRank/TestMerge classes run the corresponding phase on
fixtures and validate its output shapes. They fail until that work package lands;
that is expected. CLI-surface checks are exact-set comparisons against
``common.CLI_OPTIONS``.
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


def parser_dests(parser):
    return {action.dest for action in parser._actions} - {"help"}


def load_script(name):
    return __import__(name)


def run_script(name, argv, extra_env=None):
    env = dict(os.environ)
    env["YT_DLP"] = str(TESTS / "stub_ytdlp.py")
    env["STUB_FIXTURES"] = str(FIXTURES)
    env["STUB_STATE_DIR"] = tempfile.mkdtemp(prefix="stub-state-")
    env.update(extra_env or {})
    return subprocess.run([sys.executable, str(SCRIPTS / name), *argv],
                          capture_output=True, text=True, env=env, timeout=180)


def jsonl(text):
    return [json.loads(line) for line in text.splitlines() if line.strip()]


class SurfaceMixin:
    script = ""

    def test_parser_surface(self):
        try:
            module = load_script(self.script)
        except ImportError as error:
            self.fail(f"{self.script} not implemented yet: {error}")
        parser = module.build_parser()
        self.assertEqual(parser_dests(parser), set(common.CLI_OPTIONS[self.script]))
        self.assertTrue(callable(module.main))


class TestDataApiContract(unittest.TestCase):
    """Pin the Data API additions to the shared SOURCES/CLI/record surface.

    Design §13 items 13–14: ``validate_*`` accept every emitted record, the
    ``SOURCES`` tuple gains ``dataapi`` last, and each phase parser exposes the
    Data API flags named in ``common.CLI_OPTIONS``.
    """

    def test_sources_is_the_expected_five_tuple(self):
        self.assertIn("dataapi", common.SOURCES)
        self.assertEqual(common.SOURCES, ("ytdlp", "page", "rss", "web", "dataapi"))

    def test_find_parser_exposes_dataapi_flags(self):
        parser = load_script("yt_find").build_parser()
        dests = parser_dests(parser)
        for dest in ("dataapi", "dataapi_channels", "no_ytdlp", "quota_out"):
            self.assertIn(dest, dests)
        self.assertEqual(dests, set(common.CLI_OPTIONS["yt_find"]))

    def test_verify_parser_exposes_dataapi_flags(self):
        parser = load_script("yt_verify").build_parser()
        dests = parser_dests(parser)
        for dest in ("fetcher", "require_dataapi", "quota_out"):
            self.assertIn(dest, dests)
        self.assertEqual(dests, set(common.CLI_OPTIONS["yt_verify"]))

    def test_dataapi_source_summary_validates(self):
        summary = {"source": "dataapi", "queries": 1, "candidates": 1,
                   "status": "ok", "note": None}
        self.assertEqual(common.validate_source_summary(summary), [])

    def test_records_with_dataapi_source_validate(self):
        candidate = {
            "id": "8JA8i0Cks6Y",
            "url": "https://www.youtube.com/watch?v=8JA8i0Cks6Y",
            "title_hint": "Migrating legacy code with LLMs",
            "channel_hint": "Example Channel",
            "views_hint": None,
            "date_hint": {"value": "2026-11-10", "precision": "exact",
                          "source": "dataapi", "earliest": "2026-11-10",
                          "latest": "2026-11-10"},
            "sources": ["dataapi"],
        }
        self.assertEqual(common.validate_candidate_record(candidate), [], candidate)
        verified = {
            "id": "8JA8i0Cks6Y", "title": "Migrating legacy code with LLMs",
            "channel": "Example Channel", "channel_id": None,
            "upload_date": "20261110", "timestamp": 1762732800,
            "view_count": None, "duration": 600, "description": "desc",
            "kind": "video", "fetched_at": "2026-11-28T05:00:00Z",
            "sources": ["dataapi"], "degraded": False,
        }
        self.assertEqual(common.validate_verified_record(verified), [], verified)


class TestFind(SurfaceMixin, unittest.TestCase):
    script = "yt_find"

    def test_fixture_pipeline(self):
        with tempfile.TemporaryDirectory() as tmp:
            summary = os.path.join(tmp, "sources.json")
            result = run_script("yt_find.py", [
                "--job", str(FIXTURES / "synthetic_job.json"),
                "--page-hits", str(FIXTURES / "synthetic_hits_page.txt"),
                "--web-hits", str(FIXTURES / "synthetic_hits_web.txt"),
                "--channels", str(FIXTURES / "synthetic_channels.txt"),
                "--summary-out", summary])
            self.assertEqual(result.returncode, 0, result.stderr)
            candidates = jsonl(result.stdout)
            self.assertTrue(candidates, "expected at least one candidate")
            for record in candidates:
                self.assertEqual(common.validate_candidate_record(record), [], record)
            with open(summary, encoding="utf-8") as handle:
                for record in json.load(handle):
                    self.assertEqual(common.validate_source_summary(record), [], record)


class TestVerify(SurfaceMixin, unittest.TestCase):
    script = "yt_verify"

    def test_fixture_pipeline(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = os.path.join(tmp, "candidates.jsonl")
            with open(source, "w", encoding="utf-8") as handle:
                for video_id in ("8JA8i0Cks6Y",):
                    handle.write(json.dumps({
                        "id": video_id,
                        "url": f"https://www.youtube.com/watch?v={video_id}",
                        "title_hint": "Migrating legacy code with LLMs",
                        "channel_hint": None, "views_hint": 1000, "date_hint": None,
                        "sources": ["page"]}) + "\n")
            result = run_script("yt_verify.py", [
                "--in", source, "--after", "2026-11-02", "--before", "2026-11-16",
                "--no-cache", "--jobs", "1"])
            self.assertEqual(result.returncode, 0, result.stderr)
            records = jsonl(result.stdout)
            self.assertTrue(records)
            for record in records:
                problems = (common.validate_error_record(record)
                            if "error" in record else common.validate_verified_record(record))
                self.assertEqual(problems, [], record)


class TestRank(SurfaceMixin, unittest.TestCase):
    script = "yt_rank"

    def test_fixture_pipeline(self):
        result = run_script("yt_rank.py", [
            "--in", str(FIXTURES / "synthetic_verified.jsonl"),
            "--job", str(FIXTURES / "synthetic_job.json")])
        self.assertEqual(result.returncode, 0, result.stderr)
        report = json.loads(result.stdout)
        self.assertEqual(common.validate_report(report), [], report)
        self.assertTrue(report["results"], "expected at least one ranked result")


class TestMerge(SurfaceMixin, unittest.TestCase):
    script = "channels_merge"

    def test_fixture_pipeline(self):
        with tempfile.TemporaryDirectory() as tmp:
            channels = os.path.join(tmp, "channels.txt")
            suggestions = os.path.join(tmp, "suggestions.txt")
            with open(channels, "w", encoding="utf-8") as handle:
                handle.write("UCabcdefghijklmnopqrstuv rust # Rust\n")
            with open(suggestions, "w", encoding="utf-8") as handle:
                handle.write("UC0123456789ABCDEFGHIJKL lean # Lean — added 2026-11-17\n")
            result = run_script("channels_merge.py", [
                "--channels", channels, "--in", suggestions])
            self.assertEqual(result.returncode, 0, result.stderr)
            stats = json.loads(result.stderr.strip().splitlines()[-1])
            self.assertEqual(set(stats), {"added", "updated", "unchanged"})
            with open(channels, encoding="utf-8") as handle:
                self.assertIn("UC0123456789ABCDEFGHIJKL", handle.read())


if __name__ == "__main__":
    unittest.main()
