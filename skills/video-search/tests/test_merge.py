"""Merge tests for ``scripts/channels_merge.py`` (design §4.4.3, §8.4 merge).

Offline and file-only: each test builds a temporary ``channels.txt`` and
suggestions file, then runs ``main()`` in-process so the lock and the atomic
``os.replace`` write can be observed without a subprocess.
"""
import contextlib
import fcntl
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
SCRIPTS = ROOT / "scripts"
sys.path.insert(0, str(SCRIPTS))

import common  # noqa: E402

channels_merge = __import__("channels_merge")

CHANNEL = "UCabcdefghijklmnopqrstuv"
OTHER = "UCzyxwvutsrqponmlkjihgfe"
NEW = "UC0123456789ABCDEFGHIJKL"


class MergeCase(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.channels = self.tmp / "channels.txt"
        self.suggestions = self.tmp / "suggestions.txt"

    def merge(self, channels_text, suggestions_text):
        self.channels.write_text(channels_text, encoding="utf-8")
        self.suggestions.write_text(suggestions_text, encoding="utf-8")
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            code = channels_merge.main(["--channels", str(self.channels),
                                        "--in", str(self.suggestions)])
        self.stderr = err.getvalue()
        self.assertEqual(code, 0, self.stderr)
        stats = json.loads([line for line in self.stderr.splitlines()
                            if line.strip()][-1])
        return stats, self.channels.read_text(encoding="utf-8")


class TestMerge(MergeCase):
    def test_new_channel_appended_at_end(self):
        stats, text = self.merge(
            "# header\n\n"
            f"{CHANNEL} rust # Rust — added 2026-11-01 from seed\n",
            f"{NEW} lean # Lean — added 2026-11-17 from formal-methods\n")
        self.assertEqual(stats, {"added": 1, "updated": 0, "unchanged": 0})
        self.assertEqual(text, "# header\n\n"
                               f"{CHANNEL} rust # Rust — added 2026-11-01 from seed\n"
                               f"{NEW} lean # Lean — added 2026-11-17 from formal-methods\n")
        merged, warnings = common.parse_channels(text)
        self.assertEqual(warnings, [])
        self.assertEqual({entry["channel_id"] for entry in merged}, {CHANNEL, NEW})

    def test_existing_channel_gets_tag_union_and_keeps_comment(self):
        stats, text = self.merge(
            f"{CHANNEL} rust async  # Rust Chan — added 2026-11-01 from seed\n",
            f"{CHANNEL} rust tokio  # Suggested Name — added 2026-11-17 from x\n")
        self.assertEqual(stats, {"added": 0, "updated": 1, "unchanged": 0})
        self.assertEqual(text,
                         f"{CHANNEL} rust async tokio  # Rust Chan — "
                         "added 2026-11-01 from seed\n")

    def test_existing_channel_unchanged_when_no_new_tags(self):
        original = f"{CHANNEL} rust async  # Rust Chan — added 2026-11-01 from seed\n"
        stats, text = self.merge(original, f"{CHANNEL} async rust # other\n")
        self.assertEqual(stats, {"added": 0, "updated": 0, "unchanged": 1})
        self.assertEqual(text, original)

    def test_comments_blank_and_invalid_lines_preserved_with_warning(self):
        stats, text = self.merge(
            "# a comment\n"
            "\n"
            "NOTACHANNEL rust # invalid\n"
            f"{CHANNEL} rust # Rust\n",
            f"{NEW} lean # Lean — added 2026-11-17 from formal-methods\n")
        self.assertEqual(stats["added"], 1)
        lines = text.splitlines()
        self.assertEqual(lines[0], "# a comment")
        self.assertEqual(lines[1], "")
        self.assertEqual(lines[2], "NOTACHANNEL rust # invalid")
        self.assertEqual(lines[3], f"{CHANNEL} rust # Rust")
        self.assertEqual(lines[4],
                         f"{NEW} lean # Lean — added 2026-11-17 from formal-methods")
        self.assertIn("NOTACHANNEL", self.stderr)

    def test_atomic_write_and_lock_taken(self):
        self.channels.write_text(f"{CHANNEL} rust # Rust\n", encoding="utf-8")
        self.suggestions.write_text(f"{NEW} lean # Lean\n", encoding="utf-8")
        real_replace = os.replace
        replacements = []

        def record_replace(source, destination):
            replacements.append((source, destination))
            return real_replace(source, destination)

        with mock.patch.object(channels_merge.os, "replace",
                               side_effect=record_replace), \
                mock.patch.object(channels_merge.fcntl, "flock",
                                  wraps=channels_merge.fcntl.flock) as flock:
            with contextlib.redirect_stderr(io.StringIO()):
                code = channels_merge.main(["--channels", str(self.channels),
                                            "--in", str(self.suggestions)])
        self.assertEqual(code, 0)
        self.assertEqual(len(replacements), 1)
        source, destination = replacements[0]
        self.assertTrue(str(source).endswith("channels.txt.tmp"), source)
        self.assertEqual(str(destination), str(self.channels))
        self.assertFalse(Path(source).exists(), "temp file must be renamed away")
        self.assertEqual(flock.call_args_list[0].args[1],
                         channels_merge.fcntl.LOCK_EX)
        self.assertTrue(Path(str(self.channels) + ".lock").exists())

    def test_lock_held_across_read_merge_write(self):
        self.channels.write_text(f"{CHANNEL} rust # Rust\n", encoding="utf-8")
        self.suggestions.write_text(f"{NEW} lean # Lean\n", encoding="utf-8")
        lock_path = Path(str(self.channels) + ".lock")
        observed = {}
        real_read = channels_merge._read_entries

        def read_under_lock(path):
            with open(lock_path, "a", encoding="utf-8") as probe:
                try:
                    fcntl.flock(probe.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    observed["held"] = True
                else:
                    observed["held"] = False
                    fcntl.flock(probe.fileno(), fcntl.LOCK_UN)
            return real_read(path)

        with mock.patch.object(channels_merge, "_read_entries",
                               side_effect=read_under_lock):
            with contextlib.redirect_stderr(io.StringIO()):
                code = channels_merge.main(["--channels", str(self.channels),
                                            "--in", str(self.suggestions)])
        self.assertEqual(code, 0)
        self.assertTrue(observed.get("held"),
                        "flock must be held across the read phase")

    def test_write_failure_exits_2_and_removes_tmp(self):
        self.channels.write_text(f"{CHANNEL} rust # Rust\n", encoding="utf-8")
        self.suggestions.write_text(f"{NEW} lean # Lean\n", encoding="utf-8")
        err = io.StringIO()
        with mock.patch.object(channels_merge.os, "replace",
                               side_effect=OSError("disk full")), \
                contextlib.redirect_stderr(err):
            code = channels_merge.main(["--channels", str(self.channels),
                                        "--in", str(self.suggestions)])
        self.assertEqual(code, common.EXIT_USAGE)
        self.assertIn("disk full", err.getvalue())
        self.assertFalse(Path(str(self.channels) + ".tmp").exists())

    def test_missing_suggestions_file_exits_2(self):
        self.channels.write_text("", encoding="utf-8")
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(channels_merge.main(
                ["--channels", str(self.channels),
                 "--in", str(self.tmp / "missing.txt")]), common.EXIT_USAGE)


class TestCliSurface(unittest.TestCase):
    def test_parser_dests_match_contract(self):
        self.assertEqual(
            {action.dest for action in channels_merge.build_parser()._actions}
            - {"help"}, set(common.CLI_OPTIONS["channels_merge"]))


if __name__ == "__main__":
    unittest.main()
