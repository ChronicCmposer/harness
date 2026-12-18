"""Opt-in live end-to-end test for the video-search pipeline (design §8.4 live).

Runs the real pipeline against real YouTube through the real ``yt-dlp`` binary and
a real headless Chromium ``browse.mjs`` call per query. Network access is confined
to this module and only happens when ``VIDEO_SEARCH_LIVE=1``; the default offline
suite imports it and skips it without touching the network.

Assertions are outcome assertions: exit codes, validated record shapes, source
statuses, and non-empty ranked results. Degraded browser behaviour is asserted,
not papered over: when a page extraction fails, ``page-hits.txt`` must carry a
``# failed: <reason>`` line and the ``page`` source status must be non-``ok``.
"""
import datetime
import json
import os
import subprocess
import sys
import tempfile
import unittest
import urllib.parse
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
sys.path.insert(0, str(SCRIPTS))

import common  # noqa: E402
import dataapi  # noqa: E402
import dataapi_auth  # noqa: E402

LIVE = os.environ.get("VIDEO_SEARCH_LIVE") == "1"
NODE = os.environ.get("VIDEO_SEARCH_NODE", "/usr/bin/node")
PYTHON = sys.executable
TOPIC = "ai engineering and formal verification"
QUERIES = ["formal verification lean", "ai llm agents engineering",
           "software engineering architecture ai"]
MAX_PER_QUERY = 10
WINDOW_DAYS = 7
BROWSE_TIMEOUT_SECONDS = 90
FIND_TIMEOUT_SECONDS = 300
VERIFY_TIMEOUT_SECONDS = 600
RANK_TIMEOUT_SECONDS = 120
VERIFY_JOBS = 4
CANONICAL_EVAL = (
    "(() => { const n = new Date().toISOString(); "
    "const a = ytExtract(window.ytInitialData || {}, n); "
    "const seen = new Set(a.map(h => h.videoId)); "
    "return a.concat(ytExtractDom(document, n)"
    ".filter(h => !seen.has(h.videoId))); })()")


def live_env():
    """Environment for the real pipeline: unset overrides so defaults resolve."""
    env = dict(os.environ)
    env.pop("YT_DLP", None)
    env.pop("YT_DLP_JS_RUNTIME", None)
    env["VIDEO_SEARCH_BACKOFF_SCALE"] = "0.1"
    return env


def run(argv, timeout, cwd=ROOT):
    """Run a subprocess with an explicit timeout; fail loud on timeout or OSError."""
    try:
        return subprocess.run(argv, capture_output=True, text=True, timeout=timeout,
                              env=live_env(), cwd=str(cwd))
    except subprocess.TimeoutExpired as error:
        raise AssertionError(
            f"command timed out after {timeout}s: {' '.join(str(a) for a in argv)}"
        ) from error
    except OSError as error:
        raise AssertionError(f"could not run {argv[0]}: {error}") from error


def read_jsonl(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()
            if line.strip()]


def clean_reason(text):
    return " ".join(str(text).split())[:200] or "unknown browse failure"


def last_stderr_line(completed):
    lines = [line for line in completed.stderr.splitlines() if line.strip()]
    return clean_reason(lines[-1]) if lines else "no stderr"


def browse_lines_for(query):
    """Canonical SKILL.md §4.2 page step, one results page for ``query``."""
    search = urllib.parse.quote(query, safe="")
    return [
        {"goto": "https://www.youtube.com/results"
                 f"?search_query={search}&sp={common.SP_FILTER_WEEK}"},
        {"click": {"text": "Accept all"}, "optional": True},
        {"click": {"text": "Reject all"}, "optional": True},
        {"wait": {"ms": 2000}},
        {"scroll": {"times": 5, "pause_ms": 1500}},
        {"eval": CANONICAL_EVAL, "inject": ["snippets/yt_results.js"]},
    ]


def parse_browse_output(stdout):
    """Return the last JSON object browse.mjs printed, or None when it printed none."""
    lines = [line for line in stdout.splitlines() if line.strip()]
    if not lines:
        return None
    try:
        value = json.loads(lines[-1])
    except json.JSONDecodeError:
        return None
    return value if isinstance(value, dict) else None


def browse_failure_reason(browse_result):
    if browse_result is None:
        return "browse.mjs produced no JSON output"
    if browse_result.get("error"):
        return clean_reason(browse_result["error"])
    for step in browse_result.get("steps") or []:
        if isinstance(step, dict) and step.get("ok") is False:
            return clean_reason(step.get("error") or f"step {step.get('step')} failed")
    return "canonical snippet yielded 0 hits"


@unittest.skipUnless(LIVE, "set VIDEO_SEARCH_LIVE=1 to run the live pipeline test")
class TestLivePipeline(unittest.TestCase):
    def test_three_query_pipeline_reports_real_results(self):
        today = datetime.datetime.now(datetime.timezone.utc).date()
        after = (today - datetime.timedelta(days=WINDOW_DAYS)).isoformat()
        before = today.isoformat()

        with tempfile.TemporaryDirectory(prefix="video-search-live-") as raw_dir:
            run_dir = Path(raw_dir)
            job_path = run_dir / "job.json"
            page_hits = run_dir / "page-hits.txt"
            candidates_path = run_dir / "candidates.jsonl"
            sources_path = run_dir / "sources.json"
            prefiltered_path = run_dir / "prefiltered.jsonl"
            verified_path = run_dir / "verified.jsonl"
            report_path = run_dir / "report.json"
            job = {"topic": TOPIC, "queries": QUERIES,
                   "window": {"after": after, "before": before},
                   "max_per_query": MAX_PER_QUERY}
            job_path.write_text(json.dumps(job, indent=2) + "\n", encoding="utf-8")

            page = self._run_page_step(run_dir, page_hits)
            find_summaries = self._run_find(job_path, page_hits, sources_path,
                                            candidates_path)
            self._run_verify(candidates_path, prefiltered_path, verified_path,
                             after, before)
            report = self._run_rank(verified_path, prefiltered_path, sources_path,
                                    job_path, run_dir, report_path)
            self._assert_page_degradation(page, page_hits)
            self._assert_find_summaries(find_summaries, page["status"])
            self._assert_report(report, find_summaries, verified_path)

    def _run_page_step(self, run_dir, page_hits):
        """One real browse.mjs call per query; return expected page source facts."""
        failures = []
        hit_counts = []
        page_hits.write_text("", encoding="utf-8")
        for index, query in enumerate(QUERIES, 1):
            steps_path = run_dir / f"steps-{index}.json"
            steps_path.write_text(json.dumps(browse_lines_for(query)) + "\n",
                                  encoding="utf-8")
            completed = run([NODE, "scripts/browse.mjs", "--steps", f"@{steps_path}",
                             "--state", str(run_dir / "browse-state.json"),
                             "--timeout", str(BROWSE_TIMEOUT_SECONDS)],
                            timeout=BROWSE_TIMEOUT_SECONDS + 30)
            if completed.returncode != 0:
                raise AssertionError(
                    f"browse.mjs query {index} exited {completed.returncode}: "
                    f"{clean_reason(completed.stderr)}")
            output = completed.stdout.strip()
            parsed = parse_browse_output(output)
            parsed_hits, _, _ = common.parse_hits_lines(
                [json.dumps(parsed) if parsed is not None else output])
            hit_counts.append(len(parsed_hits))
            with page_hits.open("a", encoding="utf-8") as handle:
                if output:
                    handle.write(output + "\n")
                if not parsed_hits:
                    reason = browse_failure_reason(parsed)
                    failures.append(reason)
                    handle.write(f"# failed: {reason}\n")
        if len(hit_counts) != len(QUERIES):
            raise AssertionError(f"expected {len(QUERIES)} browse calls, "
                                 f"got {len(hit_counts)}")
        if not any(hit_counts):
            status = "failed"
        elif failures:
            status = "degraded"
        else:
            status = "ok"
        return {"status": status, "failures": len(failures),
                "hit_counts": hit_counts}

    def _run_find(self, job_path, page_hits, sources_path, candidates_path):
        completed = run([PYTHON, "scripts/yt_find.py", "--job", str(job_path),
                         "--page-hits", str(page_hits),
                         "--summary-out", str(sources_path)],
                        timeout=FIND_TIMEOUT_SECONDS)
        if completed.returncode != 0:
            raise AssertionError(
                f"yt_find.py exited {completed.returncode}: {last_stderr_line(completed)}")
        candidates_path.write_text(completed.stdout, encoding="utf-8")
        for record in read_jsonl(candidates_path):
            self.assertEqual(common.validate_candidate_record(record), [],
                             f"invalid CandidateRecord: {record}")
        summaries = json.loads(sources_path.read_text(encoding="utf-8"))
        self.assertIsInstance(summaries, list)
        return summaries

    def _run_verify(self, candidates_path, prefiltered_path, verified_path,
                    after, before):
        completed = run([PYTHON, "scripts/yt_verify.py", "--in", str(candidates_path),
                         "--after", after, "--before", before,
                         "--prefiltered-out", str(prefiltered_path),
                         "--no-cache", "--jobs", str(VERIFY_JOBS)],
                        timeout=VERIFY_TIMEOUT_SECONDS)
        if completed.returncode != 0:
            raise AssertionError(
                f"yt_verify.py exited {completed.returncode}: {last_stderr_line(completed)}")
        verified_path.write_text(completed.stdout, encoding="utf-8")
        for record in read_jsonl(verified_path):
            validator = (common.validate_error_record if "error" in record
                         else common.validate_verified_record)
            self.assertEqual(validator(record), [],
                             f"invalid verified/error record: {record}")
        for record in read_jsonl(prefiltered_path):
            self.assertEqual(common.validate_prefiltered_record(record), [],
                             f"invalid PrefilteredRecord: {record}")

    def _run_rank(self, verified_path, prefiltered_path, sources_path, job_path,
                  run_dir, report_path):
        completed = run([PYTHON, "scripts/yt_rank.py", "--in", str(verified_path),
                         "--job", str(job_path),
                         "--prefiltered", str(prefiltered_path),
                         "--sources", str(sources_path),
                         "--channels-out", str(run_dir / "suggestions.txt")],
                        timeout=RANK_TIMEOUT_SECONDS)
        if completed.returncode != 0:
            raise AssertionError(
                f"yt_rank.py exited {completed.returncode}: {last_stderr_line(completed)}")
        report_path.write_text(completed.stdout, encoding="utf-8")
        return json.loads(completed.stdout)

    def _assert_page_degradation(self, page, page_hits):
        self.assertGreaterEqual(page["failures"], 0)
        if page["failures"] == 0:
            return
        text = page_hits.read_text(encoding="utf-8")
        self.assertIn("# failed: ", text,
                      "a failed page extraction must leave a documented "
                      "'# failed: <reason>' line")
        self.assertNotEqual(page["status"], "ok",
                            "page source cannot be 'ok' when every query failed")

    def _assert_find_summaries(self, summaries, page_status):
        self.assertEqual(len(summaries), len(common.SOURCES),
                         f"expected one summary per source: {summaries}")
        by_source = {}
        for summary in summaries:
            self.assertEqual(common.validate_source_summary(summary), [],
                             f"invalid SourceSummary: {summary}")
            self.assertIn(summary["status"], common.SOURCE_STATUSES)
            by_source[summary["source"]] = summary
        self.assertEqual(set(by_source), set(common.SOURCES))
        page = by_source["page"]
        self.assertEqual(page["status"], page_status,
                         f"page source status must match browse reality: {page}")
        if page["status"] == "failed":
            self.assertTrue(page["note"], "failed page source needs a note")

    def _assert_report(self, report, find_summaries, verified_path):
        problems = common.validate_report(report)
        self.assertEqual(problems, [], f"invalid Report: {problems}")
        self.assertEqual(report["sources"], find_summaries)
        for summary in report["sources"]:
            self.assertIn(summary["status"], common.SOURCE_STATUSES)
        verified_ids = {record["id"] for record in read_jsonl(verified_path)}
        for row in report["results"]:
            self.assertIn(row["id"], verified_ids,
                          f"ranked row {row['id']} has no verified source record")
        buckets = {key: (len(value) if isinstance(value, list) else value)
                   for key, value in report["footer"].items()}
        self.assertTrue(report["results"],
                        "live run produced no ranked results (design §8.4 expects "
                        f"non-empty); sources={[(s['source'], s['status']) for s in report['sources']]} "
                        f"buckets={buckets}")



@unittest.skipUnless(LIVE, "set VIDEO_SEARCH_LIVE=1 to run the live Data API smoke")
class TestLiveDataApi(unittest.TestCase):
    """One ``search.list`` query and one two-ID ``videos.list`` call (design §13)."""

    def test_search_then_videos(self):
        auth = dataapi_auth.resolve(purpose="verify")
        if auth is None:
            self.skipTest("no YouTube Data API credentials")
        today = datetime.datetime.now(datetime.timezone.utc).date()
        after = (today - datetime.timedelta(days=WINDOW_DAYS)).isoformat()
        before = today.isoformat()

        params = dataapi.build_search_params(TOPIC, after, before, max_results=3)
        body = dataapi.get_json("search", params, auth)
        self.assertIsInstance(body, dict)
        candidates = [record for record in
                      (dataapi.parse_search_item(item) for item in body.get("items", []))
                      if record is not None]
        ids = [record["id"] for record in candidates[:2]]
        if len(ids) < 2:
            self.skipTest(f"search returned fewer than two video results ({ids})")

        sources = {video_id: ["dataapi"] for video_id in ids}
        records = dataapi.fetch_videos(ids, sources, auth, jobs=1, cache=None)
        self.assertEqual([record["id"] for record in records], ids)
        for record in records:
            if "kind" not in record:
                self.assertIn("error", record)


if __name__ == "__main__":
    unittest.main()
