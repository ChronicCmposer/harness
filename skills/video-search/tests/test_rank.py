"""Rank tests for ``scripts/yt_rank.py`` (design §4.3, §4.4, §8.4 rank).

Fully offline: every input is a temporary JSONL/JSON file built in the test.
The normative worked examples (inclusive window, one-bucket accounting, damped
score, deterministic tie-break, channel suggestions) double as assertions.
"""
import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
FIXTURES = ROOT / "tests" / "fixtures"
sys.path.insert(0, str(SCRIPTS))

import common  # noqa: E402

yt_rank = __import__("yt_rank")

CHANNEL = "UCabcdefghijklmnopqrstuv"
OTHER_CHANNEL = "UCzyxwvutsrqponmlkjihgfe"
JOB = {"topic": "rust async runtime",
       "queries": ["rust async runtime", "rust tokio tutorial", "async rust streams"],
       "window": {"after": "2026-11-02", "before": "2026-11-16"},
       "max_per_query": 40}


def record(video_id, upload="20261110", timestamp=None, views=1000, duration=600,
           kind="video", title="Rust async runtime",
           description="Rust async runtime explained.", sources=("ytdlp",),
           fetched="2026-11-17T00:00:00Z", channel="Chan One",
           channel_id=CHANNEL, degraded=False):
    return {"id": video_id, "title": title, "channel": channel,
            "channel_id": channel_id, "upload_date": upload, "timestamp": timestamp,
            "view_count": views, "duration": duration, "description": description,
            "kind": kind, "fetched_at": fetched, "sources": list(sources),
            "degraded": degraded}


def error_record(video_id, error="Video unavailable"):
    return {"id": video_id, "error": error, "fetched_at": "2026-11-17T00:00:00Z",
            "sources": ["ytdlp"]}


def job_file(directory, job=None):
    path = Path(directory) / "job.json"
    path.write_text(json.dumps(job or JOB), encoding="utf-8")
    return path


class RankCase(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)

    def run_rank(self, records, argv=(), job=None, prefiltered=None, sources=None,
                 parse_json=True):
        verified = self.tmp / "verified.jsonl"
        verified.write_text("".join(json.dumps(item) + "\n" for item in records),
                            encoding="utf-8")
        args = ["--in", str(verified), "--job", str(job_file(self.tmp, job)), *argv]
        if prefiltered is not None:
            path = self.tmp / "prefiltered.jsonl"
            path.write_text("".join(json.dumps(item) + "\n" for item in prefiltered),
                            encoding="utf-8")
            args += ["--prefiltered", str(path)]
        if sources is not None:
            path = self.tmp / "sources.json"
            path.write_text(json.dumps(sources), encoding="utf-8")
            args += ["--sources", str(path)]
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = yt_rank.main(args)
        self.stderr = err.getvalue()
        self.stdout = out.getvalue()
        self.assertEqual(code, 0, self.stderr)
        if not parse_json:
            return None
        report = json.loads(self.stdout)
        self.assertEqual(common.validate_report(report), [], report)
        return report


def ids(report):
    placed = [row["id"] for row in report["results"]]
    for key, items in report["footer"].items():
        if key != "below_top":
            placed.extend(item["id"] for item in items)
    return placed


class TestWindow(RankCase):
    def test_inclusive_window_edges(self):
        report = self.run_rank([
            record("aaaaaaaaaaa", upload="20261102", sources=("ytdlp", "page")),
            record("bbbbbbbbbbb", upload="20261116", sources=("ytdlp", "page")),
            record("ccccccccccc", upload="20261101", sources=("ytdlp", "page")),
            record("ddddddddddd", upload="20261117", sources=("ytdlp", "page"))])
        self.assertEqual({row["id"] for row in report["results"]},
                         {"aaaaaaaaaaa", "bbbbbbbbbbb"})
        self.assertEqual({item["id"] for item in report["footer"]["out_of_window"]},
                         {"ccccccccccc", "ddddddddddd"})

    def test_published_is_iso_date(self):
        report = self.run_rank([record("aaaaaaaaaaa", upload="20261110")])
        self.assertEqual(report["results"][0]["published"], "2026-11-10")


class TestBucketsAndOrder(RankCase):
    def test_each_bucket_and_evaluation_order(self):
        report = self.run_rank([
            error_record("eeeeeeeeeee"),
            record("uuuuuuuuuuu", upload=None, kind="upcoming", duration=5),
            record("ooooooooooo", upload="20260101", kind="upcoming", duration=5),
            record("ppppppppppp", kind="live", duration=5),
            record("ttttttttttt", duration=10),
            record("iiiiiiiiiii", title="Unrelated words", description="",
                   sources=("ytdlp",)),
            record("rrrrrrrrrrr")], argv=["--min-duration", "60"])
        footer = report["footer"]
        self.assertEqual([item["id"] for item in footer["errors"]], ["eeeeeeeeeee"])
        self.assertEqual([item["id"] for item in footer["unverifiable"]],
                         ["uuuuuuuuuuu"])
        self.assertEqual([item["id"] for item in footer["out_of_window"]],
                         ["ooooooooooo"])
        self.assertEqual([item["id"] for item in footer["excluded_kind"]],
                         ["ppppppppppp"])
        self.assertEqual([item["id"] for item in footer["too_short"]],
                         ["ttttttttttt"])
        self.assertEqual([item["id"] for item in footer["filtered_irrelevant"]],
                         ["iiiiiiiiiii"])
        self.assertEqual([row["id"] for row in report["results"]], ["rrrrrrrrrrr"])
        self.assertEqual(footer["too_short"][0]["duration"], 10)
        self.assertEqual(footer["filtered_irrelevant"][0]["term_hits"], 0)
        self.assertEqual(footer["out_of_window"][0]["upload_date"], "20260101")

    def test_every_input_id_lands_in_exactly_one_place(self):
        records = [error_record("eeeeeeeeeee"),
                   record("uuuuuuuuuuu", upload=None),
                   record("ooooooooooo", upload="20260101"),
                   record("ppppppppppp", kind="restricted"),
                   record("ttttttttttt", duration=10),
                   record("iiiiiiiiiii", title="Unrelated words", description="",
                          sources=("ytdlp",)),
                   record("rrrrrrrrrrr", views=3000),
                   record("sssssssssss", views=2000)]
        report = self.run_rank(records)
        placed = ids(report)
        self.assertEqual(sorted(placed), sorted(item["id"] for item in records))
        self.assertEqual(len(set(placed)), len(placed))
        self.assertEqual(report["footer"]["below_top"], 0)

    def test_beyond_top_counted_not_listed(self):
        report = self.run_rank([record("aaaaaaaaaaa", views=3000),
                                record("bbbbbbbbbbb", views=2000),
                                record("ccccccccccc", views=1000)], argv=["--top", "2"])
        self.assertEqual(len(report["results"]), 2)
        self.assertEqual(report["footer"]["below_top"], 1)
        self.assertEqual(len(ids(report)), 2)

    def test_vod_kept_and_duration_null_kept(self):
        report = self.run_rank([record("aaaaaaaaaaa", kind="vod", duration=None)])
        row = report["results"][0]
        self.assertEqual(row["kind"], "vod")
        self.assertIsNone(row["duration_s"])

    def test_min_duration_zero_disables(self):
        report = self.run_rank([record("aaaaaaaaaaa", duration=5)],
                               argv=["--min-duration", "0"])
        self.assertEqual(len(report["results"]), 1)


class TestRelevance(RankCase):
    def test_term_gate_requires_distinct_terms(self):
        report = self.run_rank([
            record("aaaaaaaaaaa", title="Rust rust", description="rust",
                   sources=("ytdlp",))], job=dict(JOB, topic="unrelated phrase"))
        self.assertEqual([item["id"] for item in report["footer"]["filtered_irrelevant"]],
                         ["aaaaaaaaaaa"])

    def test_exact_topic_phrase_passes_high_term_threshold(self):
        report = self.run_rank([
            record("aaaaaaaaaaa", title="Rust async runtime", description="")],
            argv=["--min-term-hits", "5"])
        self.assertEqual([row["id"] for row in report["results"]], ["aaaaaaaaaaa"])

    def test_two_sources_pass_high_term_threshold(self):
        report = self.run_rank([
            record("aaaaaaaaaaa", title="Unrelated words", description="",
                   sources=("ytdlp", "page"))], argv=["--min-term-hits", "5"])
        self.assertEqual([row["id"] for row in report["results"]], ["aaaaaaaaaaa"])


class TestScore(RankCase):
    def test_damped_score_order_and_tie_break(self):
        report = self.run_rank([
            record("aaaaaaaaaaa", upload="20261107", views=5000),
            record("bbbbbbbbbbb", upload="20261115", views=5000),
            record("ccccccccccc", upload="20261107", views=5000)])
        self.assertEqual([row["id"] for row in report["results"]],
                         ["bbbbbbbbbbb", "aaaaaaaaaaa", "ccccccccccc"])
        self.assertAlmostEqual(report["results"][0]["score"], 1250.0)
        self.assertAlmostEqual(report["results"][1]["score"], 416.7)

    def test_tie_on_score_breaks_by_views_then_id(self):
        weights = self.tmp / "weights.txt"
        weights.write_text(f"{CHANNEL} 2.0\n", encoding="utf-8")
        report = self.run_rank([
            record("aaaaaaaaaaa", views=1000, channel_id=CHANNEL),
            record("bbbbbbbbbbb", views=2000, channel_id=OTHER_CHANNEL),
            record("ccccccccccc", views=1000, channel_id=OTHER_CHANNEL)],
            argv=["--channel-weight", str(weights)])
        self.assertEqual(report["results"][0]["id"], "bbbbbbbbbbb")
        self.assertEqual(report["results"][1]["id"], "aaaaaaaaaaa")
        self.assertEqual(report["results"][2]["id"], "ccccccccccc")

    def test_channel_weight_and_null_views(self):
        weights = self.tmp / "weights.txt"
        weights.write_text(f"{CHANNEL} 3.0\n", encoding="utf-8")
        report = self.run_rank([
            record("aaaaaaaaaaa", views=1000, channel_id=CHANNEL),
            record("bbbbbbbbbbb", views=2000, channel_id=OTHER_CHANNEL),
            record("ccccccccccc", views=None, channel_id=CHANNEL)],
            argv=["--channel-weight", str(weights)])
        self.assertEqual([row["id"] for row in report["results"]],
                         ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"])
        null_row = report["results"][2]
        self.assertIsNone(null_row["views"])
        self.assertEqual(null_row["score"], 0.0)
        self.assertEqual(null_row["views_per_day"], 0.0)


class TestOutputShape(RankCase):
    def test_description_first_two_sentences_and_truncation(self):
        report = self.run_rank([
            record("aaaaaaaaaaa", description="One. Two. Three.", views=3000),
            record("bbbbbbbbbbb", description="X" * 400, views=2000),
            record("ccccccccccc", description="", views=1000)])
        rows = {row["id"]: row for row in report["results"]}
        self.assertEqual(rows["aaaaaaaaaaa"]["description"], "One. Two.")
        self.assertEqual(len(rows["bbbbbbbbbbb"]["description"]), 300)
        self.assertTrue(rows["bbbbbbbbbbb"]["description"].endswith("..."))
        self.assertEqual(rows["ccccccccccc"]["description"], "unknown")

    def test_multiline_description_is_flattened(self):
        report = self.run_rank([
            record("aaaaaaaaaaa",
                   description="First line\nSecond line\nThird line")])
        description = report["results"][0]["description"]
        self.assertNotIn("\n", description)
        self.assertEqual(description, "First line Second line")
        self.run_rank([record("aaaaaaaaaaa",
                              description="First line\nSecond line\nThird line")],
                      argv=["--format", "md"], parse_json=False)
        self.assertEqual(len([line for line in self.stdout.splitlines()
                              if line.startswith("| 1 |")]), 1)

    def test_non_finite_age_damping_exits_2(self):
        verified = self.tmp / "verified.jsonl"
        verified.write_text(json.dumps(record("aaaaaaaaaaa")) + "\n",
                            encoding="utf-8")
        for value in ("nan", "inf"):
            err = io.StringIO()
            with contextlib.redirect_stderr(err):
                code = yt_rank.main(["--in", str(verified),
                                     "--job", str(job_file(self.tmp)),
                                     "--age-damping", value])
            self.assertEqual(code, common.EXIT_USAGE, value)
            self.assertIn("--age-damping", err.getvalue())

    def test_report_metadata_and_params(self):
        report = self.run_rank([record("aaaaaaaaaaa")],
                               argv=["--min-duration", "30", "--min-term-hits", "1",
                                     "--age-damping", "4.0", "--top", "5"])
        self.assertEqual(report["params"], {"min_duration": 30, "min_term_hits": 1,
                                            "age_damping": 4.0, "top": 5})
        self.assertEqual(report["job"]["topic"], JOB["topic"])
        self.assertEqual(report["job"]["window"], JOB["window"])
        self.assertTrue(report["job"]["generated_from"])

    def test_sources_and_prefiltered_passthrough(self):
        hint = {"value": "2026-10-01", "precision": "exact", "source": "ytdlp",
                "earliest": "2026-10-01", "latest": "2026-10-01"}
        source = {"source": "ytdlp", "queries": 3, "candidates": 7, "status": "ok",
                  "note": None}
        report = self.run_rank([record("aaaaaaaaaaa")],
                               prefiltered=[{"id": "zzzzzzzzzzz", "date_hint": hint,
                                             "reason": "hint_before_window"}],
                               sources=[source])
        self.assertEqual(report["sources"], [source])
        self.assertEqual(report["footer"]["prefiltered"],
                         [{"id": "zzzzzzzzzzz", "date_hint": hint}])

    def test_markdown_shape(self):
        self.run_rank([record("aaaaaaaaaaa", views=5000),
                       record("bbbbbbbbbbb", upload="20260101")],
                      argv=["--format", "md"], parse_json=False)
        self.assertIn("| rank | title | channel | published | views | views/day | "
                      "duration | flags |", self.stdout)
        self.assertIn("| 1 | [Rust async runtime](https://www.youtube.com/watch?v=",
                      self.stdout)
        self.assertIn("## Sources", self.stdout)
        self.assertIn("## Footer", self.stdout)
        self.assertIn("- out_of_window: 1", self.stdout)

    def test_invalid_input_exits_2(self):
        path = self.tmp / "bad.jsonl"
        path.write_text('{"id": "short"}\n', encoding="utf-8")
        args = ["--in", str(path), "--job", str(job_file(self.tmp))]
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(yt_rank.main(args), common.EXIT_USAGE)


class TestChannelSuggestions(RankCase):
    def test_line_format_tag_selection_and_date(self):
        out = self.tmp / "suggestions.txt"
        report = self.run_rank([
            record("aaaaaaaaaaa", views=9000, channel="Chan One",
                   channel_id=CHANNEL, fetched="2026-11-17T09:00:00Z"),
            record("bbbbbbbbbbb", views=8000, channel="Chan One",
                   channel_id=CHANNEL, fetched="2026-11-16T09:00:00Z"),
            record("ccccccccccc", views=7000, channel="Chan Two",
                   channel_id=OTHER_CHANNEL, fetched="2026-11-15T09:00:00Z"),
            record("ddddddddddd", views=6000, channel=None, channel_id=None)],
            argv=["--channels-out", str(out)])
        lines = out.read_text(encoding="utf-8").splitlines()
        self.assertEqual(lines, [
            f"{CHANNEL} rust async runtime tokio tutorial  # Chan One — "
            "added 2026-11-17 from rust-async-runtime",
            f"{OTHER_CHANNEL} rust async runtime tokio tutorial  # Chan Two — "
            "added 2026-11-17 from rust-async-runtime"])
        self.assertEqual(report["results"][0]["rank"], 1)

    def test_tag_selection_counts_token_frequency(self):
        job = {"topic": "alpha alpha beta", "queries": ["beta", "beta gamma",
                                                        "alpha"],
               "window": JOB["window"], "max_per_query": 40}
        self.assertEqual(yt_rank._top_tags(job), ["alpha", "beta", "gamma"])

    def test_no_channels_out_file_without_flag(self):
        self.run_rank([record("aaaaaaaaaaa")])
        self.assertFalse((self.tmp / "suggestions.txt").exists())


class TestCliSurface(unittest.TestCase):
    def test_parser_dests_match_contract(self):
        self.assertEqual({action.dest for action in yt_rank.build_parser()._actions}
                         - {"help"}, set(common.CLI_OPTIONS["yt_rank"]))


if __name__ == "__main__":
    unittest.main()
