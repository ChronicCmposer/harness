"""Fixture-replaying fake yt-dlp for offline tests (design §8.2).

Tests set ``YT_DLP=<this file>``; ``common.resolve_ytdlp`` then invokes it as
``[sys.executable, this_file, ...]``. Fixtures are read from ``STUB_FIXTURES``
(default: tests/fixtures). ``STUB_LOG`` appends one JSON-encoded argv per call.
"""
import json
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(__file__)), "scripts"))

import common  # noqa: E402

FIXTURES = os.environ.get(
    "STUB_FIXTURES", os.path.join(os.path.dirname(os.path.dirname(__file__)), "fixtures"))
THROTTLE_STDERR = "ERROR: HTTP Error 429: Too Many Requests"


def _log_call(argv):
    path = os.environ.get("STUB_LOG")
    if not path:
        return
    with open(path, "a", encoding="utf-8") as handle:
        handle.write(json.dumps(argv) + "\n")


def _arg_value(argv, flag):
    if flag not in argv:
        return None
    index = argv.index(flag)
    return argv[index + 1] if index + 1 < len(argv) else None


def _flat_query(argv):
    if "--flat-playlist" not in argv:
        return None
    for arg in argv:
        if arg.startswith("ytsearchdate") and ":" in arg:
            return arg.split(":", 1)[1]
    return None


def _counter_hit(marker, video_id):
    """Return (exit_code, extra_stderr) while the 429xN counter is active."""
    if "x" not in marker:
        return None
    base, _, times = marker.partition("x")
    if not (base.isdigit() and times.isdigit()):
        return None
    state_dir = os.environ.get("STUB_STATE_DIR") or os.path.join(
        os.path.dirname(FIXTURES), "..", ".stub-state")
    os.makedirs(state_dir, exist_ok=True)
    counter_path = os.path.join(state_dir, f"{video_id}.count")
    try:
        with open(counter_path, encoding="utf-8") as handle:
            seen = int(handle.read().strip() or "0")
    except FileNotFoundError:
        seen = 0
    if seen >= int(times):
        return None
    with open(counter_path, "w", encoding="utf-8") as handle:
        handle.write(str(seen + 1))
    return (int(base), THROTTLE_STDERR)


def _emit_full(video_id):
    base = os.path.join(FIXTURES, "full", video_id)
    json_path = base + ".json"
    if not os.path.isfile(json_path):
        print(f"ERROR: [youtube] {video_id}: Video unavailable", file=sys.stderr)
        return 1
    exit_path = base + ".exit"
    if os.path.isfile(exit_path):
        with open(exit_path, encoding="utf-8") as handle:
            marker = handle.read().strip()
        counter = _counter_hit(marker, video_id)
        if counter is not None:
            print(counter[1], file=sys.stderr)
            return counter[0]
        with open(json_path, encoding="utf-8") as handle:
            sys.stdout.write(handle.read())
        return int(marker)
    with open(json_path, encoding="utf-8") as handle:
        sys.stdout.write(handle.read())
    stderr_path = base + ".stderr"
    if os.path.isfile(stderr_path):
        with open(stderr_path, encoding="utf-8") as handle:
            sys.stderr.write(handle.read())
    return 0


def main(argv):
    argv = list(argv)
    _log_call(argv)
    query = _flat_query(argv)
    if query is not None:
        path = os.path.join(FIXTURES, "flat", common.slugify(query) + ".jsonl")
        if not os.path.isfile(path):
            print("ERROR: no fixture", file=sys.stderr)
            return 1
        with open(path, encoding="utf-8") as handle:
            sys.stdout.write(handle.read())
        return 0
    if "-J" in argv or "--dump-single-json" in argv:
        url = _arg_value(argv, "-J") or _arg_value(argv, "--dump-single-json")
        video_id = common.normalize_video_id(url)
        if video_id is None:
            print(f"ERROR: [youtube] {url}: Video unavailable", file=sys.stderr)
            return 1
        return _emit_full(video_id)
    print("ERROR: stub_ytdlp: unsupported invocation", file=sys.stderr)
    return 1


if __name__ == "__main__":
    common.require_python()
    raise SystemExit(main(sys.argv[1:]))
