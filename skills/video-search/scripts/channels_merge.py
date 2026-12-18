#!/usr/bin/env python3
"""Merge channel suggestions into channels.txt: ID-keyed tag union, comments
preserved, invalid lines kept with a warning; flock(LOCK_EX) + tmp replace.
"""
import argparse
import fcntl
import json
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402

CHANNEL_ID = re.compile(r"UC[0-9A-Za-z_-]{22}\Z")
DEFAULT_CHANNELS = Path(__file__).resolve().parent.parent / "channels.txt"


def build_parser():
    parser = argparse.ArgumentParser(prog="channels_merge.py",
                                     description="Merge channel suggestions into channels.txt.")
    parser.add_argument("--channels", default=str(DEFAULT_CHANNELS), metavar="channels.txt")
    parser.add_argument("--in", dest="input", required=True, metavar="suggestions.txt")
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    channels_path = Path(args.channels)
    try:
        with open(Path(str(channels_path) + ".lock"), "a",
                  encoding="utf-8") as lock_handle:
            fcntl.flock(lock_handle.fileno(), fcntl.LOCK_EX)
            try:
                entries = _read_entries(channels_path)
                suggestions = _read_suggestions(Path(args.input))
                stats = _merge(entries, suggestions)
                _write(channels_path, entries)
            finally:
                fcntl.flock(lock_handle.fileno(), fcntl.LOCK_UN)
    except OSError as error:
        print(f"video-search: {error}", file=sys.stderr)
        return common.EXIT_USAGE
    print(json.dumps(stats), file=sys.stderr)
    return common.EXIT_OK

def _split_comment(line):
    match = re.search(r"\s+#", line)
    return (line[:match.start()], line[match.start():]) if match else (line, "")


def _parse_body(line):
    body, comment = _split_comment(line)
    parts = body.split()
    if not parts or not CHANNEL_ID.match(parts[0]):
        return None
    tags = parts[1:]
    if any(tag != tag.lower() or tag.startswith("#") for tag in tags):
        return None
    return {"id": parts[0], "tags": tags, "comment": comment}


def _classify(line, where, number):
    if not line.strip() or line.lstrip().startswith("#"):
        return {"kind": "verbatim", "raw": line}
    parsed = _parse_body(line)
    if parsed is None:
        print(f"video-search: {where}:{number}: invalid channel line; preserved "
              f"verbatim: {line!r}", file=sys.stderr)
        return {"kind": "verbatim", "raw": line}
    return {"kind": "channel", "raw": line, **parsed}

def _read_entries(path):
    return [_classify(line, path, number) for number, line in
            enumerate(path.read_text(encoding="utf-8").splitlines(), 1)]


def _read_suggestions(path):
    suggestions = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        parsed = _parse_body(line)
        if parsed is None:
            print(f"video-search: {path}:{number}: invalid suggestion; skipped",
                  file=sys.stderr)
            continue
        suggestions.append({"raw": line, **parsed})
    return suggestions

def _merge(entries, suggestions):
    stats = {"added": 0, "updated": 0, "unchanged": 0}
    index = {entry["id"]: entry for entry in entries if entry["kind"] == "channel"}
    for suggestion in suggestions:
        existing = index.get(suggestion["id"])
        if existing is None:
            entry = {**suggestion, "kind": "channel"}
            entries.append(entry)
            index[entry["id"]] = entry
            stats["added"] += 1
            continue
        extra = [tag for tag in suggestion["tags"] if tag not in existing["tags"]]
        if not extra:
            stats["unchanged"] += 1
            continue
        existing["tags"].extend(extra)
        existing["raw"] = (f"{existing['id']} {' '.join(existing['tags'])}"
                           f"{existing['comment']}")
        stats["updated"] += 1
    return stats


def _write(path, entries):
    tmp_path = path.with_name(path.name + ".tmp")
    try:
        with open(tmp_path, "w", encoding="utf-8") as handle:
            handle.write("".join(entry["raw"] + "\n" for entry in entries))
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(tmp_path, path)
    except OSError as error:
        tmp_path.unlink(missing_ok=True)
        raise OSError(f"cannot write {path}: {error}") from error


if __name__ == "__main__":
    common.require_python()
    raise SystemExit(main())
