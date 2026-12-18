"""Regression tests for the multi-round documentation (SKILL.md §3.2).

These execute the actual heredocs/commands from ``SKILL.md`` against synthetic
fixtures so the docs cannot drift from working code. Fully offline.
"""
import json
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
SKILL = ROOT / "SKILL.md"
sys.path.insert(0, str(SCRIPTS))

import common  # noqa: E402


def _section(name, next_name):
    text = SKILL.read_text(encoding="utf-8")
    start = text.index(name)
    end = text.index(next_name, start)
    return text[start:end]


def _first_py_heredoc(section):
    match = re.search(r"<<'PY'\n(.*?)\nPY\n", section, re.S)
    if match is None:
        raise AssertionError("no PY heredoc found in section")
    return match.group(1)


def _run_python(source, *args):
    return subprocess.run([sys.executable, "-", *args], input=source, text=True,
                          capture_output=True, check=False)


class UnionDedupeTest(unittest.TestCase):
    def test_merges_sources_and_prefers_precise_date_hint(self):
        source = _first_py_heredoc(_section("#### 3.2.4", "#### 3.2.5"))
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            for round_dir in ("round-01", "round-02"):
                (run / round_dir).mkdir()
            (run / "round-01" / "candidates.jsonl").write_text("\n".join([
                json.dumps({"id": "aaaaaaaaaaa", "url": "u", "title_hint": None,
                            "channel_hint": None, "views_hint": None,
                            "date_hint": {"value": "2026-01-01", "precision": "coarse",
                                          "source": "web"},
                            "sources": ["ytdlp"]}),
                "not json",
                "",
            ]) + "\n", encoding="utf-8")
            (run / "round-02" / "candidates.jsonl").write_text("\n".join([
                json.dumps({"id": "aaaaaaaaaaa", "url": "u", "title_hint": "Title",
                            "channel_hint": "Chan", "views_hint": 10,
                            "date_hint": {"value": "2026-01-02", "precision": "exact",
                                          "source": "dataapi"},
                            "sources": ["web"]}),
                json.dumps({"id": "bbbbbbbbbbb", "url": "u", "title_hint": "B",
                            "channel_hint": "C", "views_hint": 1, "date_hint": None,
                            "sources": ["page"]}),
            ]) + "\n", encoding="utf-8")
            proc = _run_python(source, str(run))
            self.assertEqual(proc.returncode, 0, proc.stderr)
            rows = [json.loads(line) for line in proc.stdout.splitlines()]
            self.assertEqual([row["id"] for row in rows], ["aaaaaaaaaaa", "bbbbbbbbbbb"])
            merged = rows[0]
            self.assertEqual(merged["sources"], ["ytdlp", "web"])
            self.assertEqual(merged["date_hint"]["precision"], "exact")


class PlanValidationTest(unittest.TestCase):
    def test_accepts_documented_schema(self):
        plan = {
            "topic": "live coding demonstrations", "target": 5,
            "rounds_requested": 3,
            "window": {"after": "2026-06-10", "before": "2026-12-10"},
            "max_per_query": 40, "fetcher": "auto",
            "stop": {"max_rounds": 5, "min_new_ids": 1}, "rounds": [],
        }
        self.assertEqual(common.validate_plan(plan), [])

    def test_rejects_drift(self):
        plan = {
            "topic": "", "target": 0, "rounds_requested": 9,
            "window": {"after": "2026-12-10", "before": "2026-06-10"},
            "max_per_query": 300, "fetcher": "bogus",
            "stop": {"max_rounds": 9, "min_new_ids": -1},
            "rounds": [{"round": 1, "queries": ["a", "a", "b"],
                        "new_unique_ids": -1, "gate_passed": 0,
                        "source_gaps": [1], "note": None}],
        }
        problems = common.validate_plan(plan)
        for needle in ("plan.topic", "plan.target", "plan.rounds_requested",
                       "plan.window", "plan.max_per_query", "plan.fetcher",
                       "plan.stop.max_rounds", "plan.stop.min_new_ids",
                       "queries", "new_unique_ids", "source_gaps", "note"):
            self.assertTrue(any(needle in problem for problem in problems),
                            f"missing {needle}: {problems}")


class DeadRoundTest(unittest.TestCase):
    def test_exit_four_leaves_no_candidates(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            job = run / "job.json"
            job.write_text(json.dumps({
                "topic": "offline fixture", "queries": ["a", "b", "c"],
                "window": {"after": "2026-06-10", "before": "2026-12-10"},
                "max_per_query": 40}), encoding="utf-8")
            channels = run / "channels.txt"
            channels.write_text("", encoding="utf-8")
            page = run / "page-hits.txt"
            page.write_text("", encoding="utf-8")
            web = run / "web-hits.txt"
            web.write_text("", encoding="utf-8")
            candidates = run / "candidates.jsonl"
            proc = subprocess.run([
                sys.executable, str(SCRIPTS / "yt_find.py"), "--job", str(job),
                "--page-hits", str(page), "--web-hits", str(web),
                "--channels", str(channels), "--no-ytdlp", "--no-dataapi",
                "--no-dataapi-channels", "--summary-out", str(run / "sources.json"),
                ], capture_output=True, text=True, check=False)
            # yt_find writes candidates to stdout; the §3.2.2 branch redirects to
            # candidates.jsonl.tmp and only mv's on exit 0.
            (run / "candidates.jsonl.tmp").write_text(proc.stdout, encoding="utf-8")
            self.assertEqual(proc.returncode, common.EXIT_TOTAL_SOURCE_FAILURE,
                             proc.stderr)
            self.assertFalse(candidates.exists())
            self.assertEqual((run / "candidates.jsonl.tmp").read_text(), "")


class PrepareTest(unittest.TestCase):
    def _plan(self):
        return {
            "topic": "live coding", "target": 5, "rounds_requested": 2,
            "window": {"after": "2026-06-10", "before": "2026-12-10"},
            "max_per_query": 40, "fetcher": "auto",
            "stop": {"max_rounds": 5, "min_new_ids": 1},
            "rounds": [
                {"round": 1, "queries": ["live coding", "pair programming", "tty"],
                 "new_unique_ids": 10, "gate_passed": 4, "source_gaps": [], "note": ""},
                {"round": 2, "queries": ["Live Coding", "neovim live", "stream"],
                 "new_unique_ids": 2, "gate_passed": 1, "source_gaps": [], "note": ""},
                {"round": 3, "queries": ["dead lane one", "dead lane two", "dead lane three"],
                 "new_unique_ids": 0, "gate_passed": 0, "source_gaps": ["page"],
                 "note": "dead", "dead": True},
            ],
        }

    def test_prepare_builds_union_job_and_sources(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            (run / "plan.json").write_text(json.dumps(self._plan()), encoding="utf-8")
            for name, item in (("round-01", {"source": "ytdlp", "queries": 3,
                                             "candidates": 10, "status": "ok",
                                             "note": None}),
                               ("round-02", {"source": "ytdlp", "queries": 3,
                                             "candidates": 5, "status": "degraded",
                                             "note": "429"})):
                (run / name).mkdir()
                (run / name / "sources.json").write_text(json.dumps([item]),
                                                        encoding="utf-8")
            proc = subprocess.run(
                [sys.executable, str(SCRIPTS / "rounds.py"), "prepare", "--run", str(run)],
                capture_output=True, text=True, check=False)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            job = json.loads((run / "final-job.json").read_text(encoding="utf-8"))
            self.assertEqual(job["queries"], ["live coding", "pair programming", "tty",
                                              "neovim live", "stream"])
            self.assertNotIn("dead lane one", job["queries"])
            self.assertNotIn("rounds", job)
            sources = json.loads((run / "all-sources.json").read_text(encoding="utf-8"))
            self.assertEqual(len(sources), 2)
            self.assertEqual([item["status"] for item in sources], ["ok", "degraded"])
            env = subprocess.run(
                [sys.executable, str(SCRIPTS / "rounds.py"), "vars", "--run", str(run)],
                capture_output=True, text=True, check=False)
            self.assertEqual(env.returncode, 0, env.stderr)
            self.assertIn("AFTER='2026-06-10'", env.stdout)
            self.assertIn("TARGET='5'", env.stdout)

    def test_vars_shell_quotes_window_values(self):
        with tempfile.TemporaryDirectory() as tmp:
            run = Path(tmp)
            plan = self._plan()
            (run / "plan.json").write_text(json.dumps(plan), encoding="utf-8")
            (run / "final-job.json").write_text(json.dumps({
                "topic": plan["topic"], "queries": [],
                "window": {"after": "2026-06-10'; touch /tmp/pwned; echo '",
                           "before": "2026-12-10"},
                "max_per_query": 40}), encoding="utf-8")
            env = subprocess.run(
                [sys.executable, str(SCRIPTS / "rounds.py"), "vars", "--run", str(run)],
                capture_output=True, text=True, check=False)
            self.assertEqual(env.returncode, 0, env.stderr)
            self.assertIn("AFTER='2026-06-10'\\''; touch /tmp/pwned; echo '\\'''",
                          env.stdout)
            self.assertNotIn("AFTER='2026-06-10'; touch", env.stdout)
            self.assertIn("TARGET='5'", env.stdout)

    def test_validate_plan_command_exits_two_on_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "plan.json"
            plan = self._plan()
            plan["target"] = 0
            path.write_text(json.dumps(plan), encoding="utf-8")
            proc = subprocess.run(
                [sys.executable, str(SCRIPTS / "rounds.py"), "validate-plan", str(path)],
                capture_output=True, text=True, check=False)
            self.assertEqual(proc.returncode, common.EXIT_USAGE)
            self.assertIn("plan.target", proc.stderr)


if __name__ == "__main__":
    unittest.main()
