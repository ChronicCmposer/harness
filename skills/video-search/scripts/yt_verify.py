#!/usr/bin/env python3
"""Phase 2: hint pre-filter + authoritative verification (design §4.2, §5, §6).

Reads ``CandidateRecord`` JSONL, drops hints that cannot fall in the window
(3-day margin), then fetches every surviving id with either ``yt-dlp -J``
(default) or the YouTube Data API ``videos.list`` (opt-in). The fetcher is
resolved from a sentinel before any resolver/auth/cache work (§5.1); one
fetcher is used per invocation. yt-dlp emits in completion order, Data API in
input order. Progress, throttle/quota events, and warnings go to stderr.
"""
import argparse
import concurrent.futures
import datetime
import heapq
import json
import os
import random
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402
import dataapi  # noqa: E402
import dataapi_auth  # noqa: E402

CACHE_TTL_SECONDS = 6 * 60 * 60
HALVING_WINDOW_SECONDS = 30
BACKOFF_BASE_SECONDS = 60
MAX_ATTEMPTS = 3
REQUEST_INTERVAL_ENV = "VIDEO_SEARCH_REQUEST_INTERVAL"
FETCH_TIMEOUT_SECONDS = 120
NO_RUNTIME_MARKER = "No supported JavaScript runtime"
DATAAPI_ENV = "VIDEO_SEARCH_DATAAPI"
# Error reasons that mean the credential/config is unusable (§6, §8).
AUTH_ERROR_REASONS = ("keyInvalid", "ipRefererBlocked", "accessNotConfigured",
                      "SERVICE_DISABLED", "forbidden", "insufficientPermissions",
                      "invalid_grant")

_now = time.monotonic


class _FetcherError(Exception):
    """A fetcher preflight failure carrying the process exit code."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


def build_parser():
    parser = argparse.ArgumentParser(prog="yt_verify.py",
                                     description="Verify candidate videos with yt-dlp.")
    parser.add_argument("--in", dest="input", required=True, metavar="candidates.jsonl")
    parser.add_argument("--after", required=True, metavar="YYYY-MM-DD")
    parser.add_argument("--before", required=True, metavar="YYYY-MM-DD")
    parser.add_argument("--prefiltered-out", metavar="prefiltered.jsonl")
    parser.add_argument("--no-prefilter", action="store_true")
    parser.add_argument("--jobs", type=int, default=None, metavar="N")
    parser.add_argument("--cache", default=os.path.join(common.cache_dir(), "cache.db"),
                        metavar="PATH")
    parser.add_argument("--no-cache", action="store_true")
    parser.add_argument("--fetcher", choices=("auto", "dataapi", "ytdlp"), default=None,
                        help="verification backend; default resolved at runtime")
    parser.add_argument("--require-dataapi", dest="require_dataapi", action="store_true",
                        help="require the Data API (strict alias for --fetcher dataapi)")
    parser.add_argument("--quota-out", dest="quota_out", metavar="PATH",
                        help="write the Data API quota ledger to PATH.verify.json")
    return parser


def main(argv=None):
    common.require_python()
    args = build_parser().parse_args(argv)
    try:
        requested = _resolve_requested_fetcher(args)
        _validate_window(args.after, args.before)
        scale = _scale_from_env()
        interval = _interval_from_env()
    except ValueError as error:
        print(f"video-search: {error}", file=sys.stderr)
        return common.EXIT_USAGE
    try:
        candidates = _read_candidates(args.input)
    except (OSError, ValueError) as error:
        print(f"video-search: {error}", file=sys.stderr)
        return common.EXIT_USAGE

    try:
        concrete, auth = _select_fetcher(requested)
    except _FetcherError as error:
        return error.code

    try:
        jobs = _jobs_from_args(args.jobs, concrete)
    except ValueError as error:
        print(f"video-search: {error}", file=sys.stderr)
        return common.EXIT_USAGE

    command = runtime = None
    degraded = False
    if concrete == "ytdlp":
        command, runtime, degraded = _resolve_ytdlp()

    cache = _open_cache_safely(args)
    # A ledger always exists on the Data API path (one quota event per phase,
    # §7); a pure yt-dlp run has none and emits no quota event.
    ledger = dataapi.QuotaLedger() if concrete == "dataapi" else None
    status = common.EXIT_OK
    try:
        try:
            survivors, sources_by_id = _prefilter(candidates, args)
        except OSError as error:
            print(f"video-search: cannot write --prefiltered-out: {error}",
                  file=sys.stderr)
            return common.EXIT_USAGE
        if concrete == "dataapi":
            status = _run_dataapi(requested, survivors, sources_by_id, jobs, auth,
                                  cache, ledger, scale, interval)
        else:
            _verify_candidates(survivors, sources_by_id, jobs, scale, interval,
                               command, runtime, cache, degraded=degraded)
    finally:
        if cache is not None:
            cache.close()
    if ledger is not None:
        if args.quota_out:
            ledger.write(f"{args.quota_out}.verify.json", "verify")
        dataapi.emit_dataapi_quota_event("verify", ledger)
    return status


def _resolve_requested_fetcher(args):
    """Resolve the sentinel ``--fetcher`` (§5.1) before any resolver/auth work."""
    explicit = args.fetcher
    if args.require_dataapi and explicit is not None and explicit != "dataapi":
        raise ValueError(f"--require-dataapi cannot be combined with --fetcher {explicit}; "
                         "use --fetcher dataapi")
    if explicit is not None:
        return explicit
    if args.require_dataapi:
        return "dataapi"
    if os.environ.get(DATAAPI_ENV) == "1":
        return "auto"
    return "auto"


def _select_fetcher(requested):
    """Map ``auto``/``dataapi``/``ytdlp`` to a concrete fetcher + credential (§5.1)."""
    if requested == "ytdlp":
        _announce("ytdlp", "default account-free path")
        return "ytdlp", None
    strict = requested == "dataapi"
    try:
        auth = dataapi_auth.resolve(mode=None, purpose="verify", strict=strict)
    except dataapi_auth.AuthError as error:
        print(f"video-search: Data API credentials unusable: {error}", file=sys.stderr)
        raise _FetcherError(common.EXIT_ENV) from error
    if auth is None:
        if strict:
            print("video-search: Data API credentials unavailable; strict mode "
                  "requires a usable credential", file=sys.stderr)
            raise _FetcherError(common.EXIT_ENV)
        _announce("ytdlp", "auto: no usable Data API credential")
        return "ytdlp", None
    _announce("dataapi", f"credential resolved ({auth.get('kind')})")
    return "dataapi", auth


def _announce(fetcher, reason):
    print(f"video-search: fetcher={fetcher} ({reason})", file=sys.stderr)


def _resolve_ytdlp():
    command = common.resolve_ytdlp()
    runtime = common.resolve_js_runtime()
    if runtime is None:
        print("video-search: WARNING: no supported JavaScript runtime resolved; "
              "every verification record is degraded", file=sys.stderr)
    return command, runtime, runtime is None


def _run_dataapi(requested, survivors, sources_by_id, jobs, auth, cache, ledger,
                 scale, interval):
    """Fetch via ``videos.list``; restart once as yt-dlp on a pre-record auth error."""
    outcome = _verify_candidates_dataapi(survivors, sources_by_id, jobs, auth, cache, ledger)
    if outcome == "fallback":
        if requested == "dataapi":
            print("video-search: Data API auth/config error before any record; "
                  "strict mode fails", file=sys.stderr)
            return common.EXIT_ENV
        _announce("ytdlp", "Data API auth/config error before any record; restarting")
        command, runtime, degraded = _resolve_ytdlp()
        _verify_candidates(survivors, sources_by_id, jobs, scale, interval,
                           command, runtime, cache, degraded=degraded)
        return common.EXIT_OK
    if outcome == "auth_partial" and requested == "dataapi":
        return common.EXIT_ENV
    return common.EXIT_OK


def _validate_window(after, before):
    after_day, before_day = _parse_date(after), _parse_date(before)
    if after_day is None or before_day is None:
        raise ValueError("--after/--before must be absolute YYYY-MM-DD dates")
    if after_day > before_day:
        raise ValueError("--after must be <= --before")


def _parse_date(value):
    try:
        day = datetime.date.fromisoformat(value)
    except (TypeError, ValueError):
        return None
    return day if day.isoformat() == value else None


def _scale_from_env():
    raw = os.environ.get("VIDEO_SEARCH_BACKOFF_SCALE", "1.0")
    try:
        scale = float(raw)
    except ValueError as error:
        raise ValueError(f"VIDEO_SEARCH_BACKOFF_SCALE must be a number, got {raw!r}") \
            from error
    if scale < 0:
        raise ValueError("VIDEO_SEARCH_BACKOFF_SCALE must be >= 0")
    return scale


def _interval_from_env():
    raw = os.environ.get(REQUEST_INTERVAL_ENV, "0")
    try:
        interval = float(raw)
    except ValueError as error:
        raise ValueError(f"{REQUEST_INTERVAL_ENV} must be a number, got {raw!r}") \
            from error
    return max(0.0, interval)


def _jobs_from_args(value, fetcher):
    """Resolve ``--jobs``; the Data API defaults to 1 worker, yt-dlp to all CPUs."""
    if value is None:
        jobs = 1 if fetcher == "dataapi" else (os.cpu_count() or 1)
    else:
        jobs = value
    if jobs < 1:
        raise ValueError("--jobs must be >= 1")
    return jobs


def _read_candidates(path):
    records = []
    with open(path, encoding="utf-8") as handle:
        for number, line in enumerate(handle, 1):
            if not line.strip():
                continue
            try:
                record = json.loads(line)
            except json.JSONDecodeError as error:
                raise ValueError(f"{path}:{number}: invalid JSON: {error}") from error
            problems = common.validate_candidate_record(record)
            if problems:
                raise ValueError(f"{path}:{number}: {problems[0]}")
            records.append(record)
    return records


def _prefilter(candidates, args):
    """Apply the 2a hint pre-filter; return surviving ids and their sources."""
    survivors, sources_by_id, handle = [], {}, None
    try:
        if args.prefiltered_out:
            handle = open(args.prefiltered_out, "w", encoding="utf-8")
        for record in candidates:
            video_id = record["id"]
            sources_by_id[video_id] = record["sources"]
            if not args.no_prefilter:
                keep, reason = common.prefilter_decision(
                    record.get("date_hint"), args.after, args.before)
                if not keep:
                    if handle is not None:
                        handle.write(json.dumps({"id": video_id,
                                                 "date_hint": record["date_hint"],
                                                 "reason": reason}) + "\n")
                    _progress(video_id, "prefiltered")
                    continue
            survivors.append(video_id)
    finally:
        if handle is not None:
            handle.close()
    return survivors, sources_by_id


def _open_cache_safely(args):
    """Open the cache, or warn once and continue uncached (design §6)."""
    if args.no_cache:
        return None
    try:
        return _open_cache(args.cache)
    except (OSError, sqlite3.Error) as error:
        print(f"video-search: WARNING: cache disabled: {error}", file=sys.stderr)
        return None


def _open_cache(path):
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    connection = sqlite3.connect(path)
    try:
        _ensure_cache_schema(connection)
        connection.commit()
    except sqlite3.Error:
        connection.close()
        raise
    return _Cache(connection)


def _ensure_cache_schema(connection):
    """Create the ``(id, origin)`` schema, migrating an origin-less ``videos`` table."""
    row = connection.execute(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'videos'").fetchone()
    if row is None:
        connection.execute(
            "CREATE TABLE videos (id TEXT NOT NULL, origin TEXT NOT NULL, "
            "json TEXT NOT NULL, fetched_at TEXT NOT NULL, PRIMARY KEY (id, origin))")
        return
    columns = {info[1] for info in connection.execute("PRAGMA table_info(videos)").fetchall()}
    if "origin" in columns:
        return
    connection.execute(
        "CREATE TABLE IF NOT EXISTS videos_v2 (id TEXT NOT NULL, origin TEXT NOT NULL, "
        "json TEXT NOT NULL, fetched_at TEXT NOT NULL, PRIMARY KEY (id, origin))")
    connection.execute(
        "INSERT OR REPLACE INTO videos_v2 (id, origin, json, fetched_at) "
        "SELECT id, 'ytdlp', json, fetched_at FROM videos")
    connection.execute("DROP TABLE videos")
    connection.execute("ALTER TABLE videos_v2 RENAME TO videos")


class _Cache:
    """Optimization-only cache: any database fault degrades it to a miss (§6)."""

    def __init__(self, connection):
        self._connection = connection
        self._offline = False

    def get(self, video_id, origin):
        return None if self._offline else _cache_get(self._connection, video_id, origin)

    def put(self, record, origin):
        if self._offline:
            return
        try:
            _cache_put(self._connection, record, origin)
        except sqlite3.DatabaseError as error:
            self._offline = True
            print(f"video-search: WARNING: cache disabled: {error}", file=sys.stderr)

    def close(self):
        self._connection.close()


def _cache_get(connection, video_id, origin):
    try:
        row = connection.execute(
            "SELECT json, fetched_at FROM videos WHERE id = ? AND origin = ?",
            (video_id, origin)).fetchone()
    except sqlite3.DatabaseError:
        return None
    if row is None or _cache_age_seconds(row[1]) > CACHE_TTL_SECONDS:
        return None
    try:
        record = json.loads(row[0])
    except json.JSONDecodeError:
        return None
    return record if isinstance(record, dict) else None


def _cache_age_seconds(fetched_at):
    try:
        fetched = datetime.datetime.strptime(fetched_at, "%Y-%m-%dT%H:%M:%SZ")
    except (TypeError, ValueError):
        return CACHE_TTL_SECONDS + 1
    now = datetime.datetime.now(datetime.timezone.utc)
    return (now - fetched.replace(tzinfo=datetime.timezone.utc)).total_seconds()


def _cache_put(connection, record, origin):
    connection.execute(
        "INSERT OR REPLACE INTO videos (id, origin, json, fetched_at) VALUES (?, ?, ?, ?)",
        (record["id"], origin, json.dumps(record), record["fetched_at"]))
    connection.commit()


def _verify_candidates_dataapi(survivors, sources_by_id, jobs, auth, cache, ledger=None):
    """Fetch every survivor via ``videos.list`` and emit in input order (§5.2, §5.6).

    Per-attempt quota accounting is owned by ``get_json`` (Amendment 1); the
    caller never records the same invocation, so a successful all-missing batch
    is a plain call, not an error (D1/D3).
    """
    records = list(dataapi.fetch_videos(survivors, sources_by_id, auth,
                                       jobs=jobs, cache=cache, ledger=ledger))
    auth_error = any(_is_auth_error(record) for record in records)
    has_record = any("error" not in record for record in records)
    if auth_error and not has_record and records:
        return "fallback"
    for record in records:
        _emit(record)
        _progress(record["id"], "error" if "error" in record else "ok")
    return "auth_partial" if auth_error else "ok"


def _is_auth_error(record):
    if "error" not in record:
        return False
    text = str(record.get("error", ""))
    return any(reason in text for reason in AUTH_ERROR_REASONS)


def _verify_candidates(survivors, sources_by_id, jobs, scale, interval, command, runtime,
                       cache, degraded):
    """Schedule fetches in input order with adaptive throttling (§4.2 2c)."""
    policy = _Throttle(jobs, scale)
    ready, delayed, in_flight = list(survivors), [], {}
    next_start = _now()

    def fetch(video_id, start_at):
        delay = start_at - _now()
        if delay > 0:
            time.sleep(delay)
        return _fetch_metadata(command, runtime, video_id, scale)

    def dispatch(executor):
        nonlocal next_start
        while len(in_flight) < policy.jobs and ready:
            video_id = ready.pop(0)
            cached = cache.get(video_id, "ytdlp") if cache is not None else None
            if cached is not None:
                cached["sources"] = sources_by_id[video_id]
                if degraded:
                    cached["degraded"] = True
                _emit(cached)
                _progress(video_id, "cached")
                continue
            start_at = max(_now(), next_start)
            next_start = start_at + interval
            in_flight[executor.submit(fetch, video_id, start_at)] = video_id

    def complete(video_id, exit_code, stdout, stderr):
        if NO_RUNTIME_MARKER in stderr:
            sys.stderr.write(stderr if stderr.endswith("\n") else stderr + "\n")
        pattern = _throttle_pattern(stderr)
        if pattern is not None:
            halved, wake_at, error = policy.on_throttle(_now(), video_id, pattern)
            if halved:
                print(json.dumps({"event": "throttle", "jobs": policy.jobs,
                                  "reason": pattern}), file=sys.stderr)
            if error is not None:
                _emit(_error_record(video_id, error, sources_by_id[video_id]))
                _progress(video_id, "error")
            else:
                heapq.heappush(delayed, (wake_at, video_id))
                _progress(video_id, "retry")
            return
        record = _result_record(video_id, exit_code, stdout, stderr,
                                sources_by_id[video_id], degraded)
        _emit(record)
        if "error" in record:
            _progress(video_id, "error")
            return
        _progress(video_id, "ok")
        if cache is not None and not record["degraded"]:
            cache.put(record, "ytdlp")

    with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as executor:
        while ready or delayed or in_flight:
            now = _now()
            while delayed and delayed[0][0] <= now:
                ready.append(heapq.heappop(delayed)[1])
            dispatch(executor)
            if not in_flight:
                if not delayed:
                    break
                time.sleep(max(0.0, delayed[0][0] - now))
                continue
            timeout = max(0.0, delayed[0][0] - _now()) if delayed else None
            done, _ = concurrent.futures.wait(
                in_flight, timeout=timeout,
                return_when=concurrent.futures.FIRST_COMPLETED)
            for future in done:
                complete(in_flight.pop(future), *future.result())


class _Throttle:
    """Adaptive-throttling policy (§4.2 2c); pure and free of sleeping."""

    def __init__(self, jobs, scale):
        self.jobs = jobs
        self.scale = scale
        self._attempts = {}
        self._last_halving = None

    def on_throttle(self, now, video_id, pattern):
        """Return (halved, wake_at_or_None, error_or_None) for one throttle."""
        window = HALVING_WINDOW_SECONDS * self.scale
        halved = self._last_halving is None or now - self._last_halving >= window
        if halved:
            self.jobs = max(1, self.jobs // 2)
            self._last_halving = now
        attempt = self._attempts.get(video_id, 0) + 1
        self._attempts[video_id] = attempt
        if attempt > MAX_ATTEMPTS:
            return (halved, None, f"throttled: {pattern}")
        wake_at = now + BACKOFF_BASE_SECONDS * 2 ** (attempt - 1) * self.scale
        return (halved, wake_at, None)


def _fetch_metadata(command, runtime, video_id, scale):
    """Run one authoritative yt-dlp fetch; returns (exit_code, stdout, stderr)."""
    if scale > 0:
        time.sleep(random.uniform(0.5, 1.5) * scale)
    argv = list(command)
    if runtime is not None:
        argv.extend(["--js-runtimes", runtime])
    argv.extend(["-J", f"https://www.youtube.com/watch?v={video_id}"])
    try:
        process = subprocess.run(argv, capture_output=True, text=True,
                                 timeout=FETCH_TIMEOUT_SECONDS)
    except subprocess.TimeoutExpired:
        return (124, "", f"ERROR: yt-dlp timed out after {FETCH_TIMEOUT_SECONDS}s")
    except OSError as error:
        return (1, "", f"ERROR: could not run yt-dlp: {error}")
    return (process.returncode, process.stdout, process.stderr)


def _throttle_pattern(stderr):
    return next((pattern for pattern in common.THROTTLE_PATTERNS if pattern in stderr),
                None)


def _result_record(video_id, exit_code, stdout, stderr, sources, degraded):
    if exit_code != 0:
        return _error_record(video_id, _last_stderr_line(stderr, exit_code), sources)
    try:
        data = json.loads(stdout)
    except json.JSONDecodeError:
        return _error_record(video_id, "invalid JSON from yt-dlp", sources)
    if not isinstance(data, dict):
        return _error_record(video_id, "invalid JSON from yt-dlp", sources)
    return _verified_record(data, video_id, sources, degraded or NO_RUNTIME_MARKER in stderr)


def _verified_record(data, video_id, sources, degraded):
    return {
        "id": video_id,
        "title": _text(data.get("title")),
        "channel": _optional_str(data.get("channel")),
        "channel_id": _optional_str(data.get("channel_id")),
        "upload_date": _upload_date(data.get("upload_date")),
        "timestamp": _optional_int(data.get("timestamp")),
        "view_count": _optional_int(data.get("view_count")),
        "duration": _optional_int(data.get("duration")),
        "description": _text(data.get("description")),
        "kind": common.classify_kind(data),
        "fetched_at": common.utc_now_iso(),
        "sources": list(sources),
        "degraded": degraded,
    }


def _error_record(video_id, error, sources):
    return {"id": video_id, "error": error[:300],
            "fetched_at": common.utc_now_iso(), "sources": list(sources)}


def _last_stderr_line(stderr, exit_code):
    lines = [line.strip() for line in stderr.splitlines() if line.strip()]
    return lines[-1] if lines else f"yt-dlp failed with exit {exit_code}"


def _text(value):
    return value if isinstance(value, str) else ""


def _optional_str(value):
    return value if isinstance(value, str) else None


def _optional_int(value):
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def _upload_date(value):
    if isinstance(value, str) and len(value) == 8 and value.isdigit():
        return value
    return None


def _emit(record):
    print(json.dumps(record))


def _progress(video_id, status):
    print(json.dumps({"id": video_id, "status": status}), file=sys.stderr)


if __name__ == "__main__":
    raise SystemExit(main())
