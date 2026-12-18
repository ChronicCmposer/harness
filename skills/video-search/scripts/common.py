"""THE CONTRACT for the video-search skill (design §5.2, §5.3, §4.1.2, §4.2, §4.3.1).

Pure constants, record shapes, validators, and helpers. Every other Python script
imports from here; nothing here may be redefined or shadowed elsewhere.
"""
import datetime
import json
import os
import re
import sys
import urllib.parse
from typing import TypedDict

EXIT_OK = 0
EXIT_USAGE = 2
EXIT_ENV = 3
EXIT_TOTAL_SOURCE_FAILURE = 4
SOURCES = ("ytdlp", "page", "rss", "web", "dataapi")
SP_FILTER_WEEK = "EgIIAw%3D%3D"
SP_FILTER_MONTH = "EgIIBA%3D%3D"
PREFILTER_MARGIN_DAYS = 3
STOPWORDS = frozenset((
    "a an and are as at be by can do for from has have how i if in into is it its me "
    "my new no not of on or our so than that the their this to up us use using vs was "
    "we what when where which who why will with you your").split())
THROTTLE_PATTERNS = ["HTTP Error 429", "Too Many Requests",
                     "Sign in to confirm you", "confirm you're not a bot"]
CLI_OPTIONS = {
    "yt_find": frozenset({"job", "web_hits", "page_hits", "channels", "summary_out",
                          "rss_base", "dataapi", "dataapi_channels", "no_ytdlp",
                          "quota_out"}),
    "yt_verify": frozenset({"input", "after", "before", "prefiltered_out", "no_prefilter",
                            "jobs", "cache", "no_cache", "fetcher", "require_dataapi",
                            "quota_out"}),
    "yt_rank": frozenset({"input", "job", "prefiltered", "sources", "min_duration",
                          "min_term_hits", "age_damping", "channel_weight", "top",
                          "format", "channels_out"}),
    "channels_merge": frozenset({"channels", "input"}),
}
KINDS = ("video", "vod", "upcoming", "live", "restricted")
SOURCE_STATUSES = ("ok", "degraded", "failed", "not_provided", "skipped")
PRECISIONS = ("exact", "day", "coarse")
PREFILTER_REASONS = ("hint_before_window", "hint_after_window")

# Record shapes (§5.3). Plain dicts at runtime; TypedDicts are for type checking.
DateHint = TypedDict("DateHint", {"value": str, "precision": str, "source": str,
                                  "earliest": str, "latest": str})
CandidateRecord = TypedDict("CandidateRecord", {
    "id": str, "url": str, "title_hint": str | None, "channel_hint": str | None,
    "views_hint": int | None, "date_hint": DateHint | None, "sources": list[str]})
VerifiedRecord = TypedDict("VerifiedRecord", {
    "id": str, "title": str, "channel": str | None, "channel_id": str | None,
    "upload_date": str | None, "timestamp": int | None, "view_count": int | None,
    "duration": int | None, "description": str, "kind": str, "fetched_at": str,
    "sources": list[str], "degraded": bool})
ErrorRecord = TypedDict("ErrorRecord", {"id": str, "error": str, "fetched_at": str,
                                        "sources": list[str]})
PrefilteredRecord = TypedDict("PrefilteredRecord", {"id": str, "date_hint": DateHint,
                                                   "reason": str})
SourceSummary = TypedDict("SourceSummary", {
    "source": str, "queries": int, "candidates": int, "status": str, "note": str | None})
ResultRow = TypedDict("ResultRow", {
    "rank": int, "id": str, "title": str, "url": str, "channel": str | None,
    "channel_id": str | None, "published": str, "views": int | None,
    "views_per_day": float, "score": float, "duration_s": int | None, "kind": str,
    "description": str, "sources": list[str], "degraded": bool, "fetched_at": str})
Report = TypedDict("Report", {"job": dict, "params": dict, "sources": list[SourceSummary],
                              "results": list[ResultRow], "footer": dict})

_VIDEO_ID = re.compile(r"[A-Za-z0-9_-]{11}\Z")
_DATE = re.compile(r"\d{4}-\d{2}-\d{2}\Z")
_ISO_Z = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z\Z")
_UPLOAD_DATE = re.compile(r"\d{8}\Z")
_CHANNEL_ID = re.compile(r"UC[0-9A-Za-z_-]{22}\Z")


MIN_PYTHON = (3, 10)


def require_python():
    """Exit 3 unless running Python 3.10+ (override: VIDEO_SEARCH_ALLOW_PY=1)."""
    if sys.version_info[:2] >= MIN_PYTHON or os.environ.get("VIDEO_SEARCH_ALLOW_PY") == "1":
        return None
    print(f"video-search: requires Python 3.10+; found {sys.version.split()[0]}",
          file=sys.stderr)
    raise SystemExit(EXIT_ENV)


def cache_dir():
    """Return the persistent video-search cache directory (XDG-aware)."""
    base = os.environ.get("XDG_CACHE_HOME") or "/cache"
    return os.path.join(base, "video-search")


def _parse_date(value):
    if not isinstance(value, str) or not _DATE.match(value):
        return None
    try:
        return datetime.date.fromisoformat(value)
    except ValueError:
        return None


def _parse_iso_date(value):
    return _parse_date(value[:10]) if isinstance(value, str) and len(value) >= 10 else None


def _days_in_month(year, month):
    if month == 2:
        return 29 if year % 4 == 0 and (year % 100 != 0 or year % 400 == 0) else 28
    return 30 if month in (4, 6, 9, 11) else 31


def _shift_months(day, months):
    year, month_index = divmod(day.year * 12 + (day.month - 1) + months, 12)
    month = month_index + 1
    return datetime.date(year, month, min(day.day, _days_in_month(year, month)))


def parse_job(job):
    """Validate and normalize a job dict (§4.1). Raises ValueError; callers exit 2."""
    if not isinstance(job, dict):
        raise ValueError("job: must be a JSON object")
    unknown = set(job) - {"topic", "queries", "window", "max_per_query"}
    if unknown:
        raise ValueError(f"job: unknown key(s): {', '.join(sorted(unknown))}")
    topic = job.get("topic")
    if not isinstance(topic, str) or not topic.strip():
        raise ValueError("job.topic: must be a non-empty string")
    queries = job.get("queries")
    if not isinstance(queries, list) or len(queries) < 3:
        raise ValueError("job.queries: must be a list of at least 3 queries")
    stripped = []
    for query in queries:
        if not isinstance(query, str) or not query.strip():
            raise ValueError("job.queries: every query must be a non-empty string")
        stripped.append(query.strip())
    if len({q.lower() for q in stripped}) != len(stripped):
        raise ValueError("job.queries: queries must be distinct (case-insensitive)")
    window = job.get("window")
    if not isinstance(window, dict):
        raise ValueError("job.window: must be an object with after/before")
    after, before = _parse_date(window.get("after")), _parse_date(window.get("before"))
    if after is None or before is None:
        raise ValueError("job.window: after/before must be absolute YYYY-MM-DD dates")
    if after > before:
        raise ValueError("job.window: after must be <= before")
    if after < datetime.date.min + datetime.timedelta(days=PREFILTER_MARGIN_DAYS):
        raise ValueError(
            "job.window: after is too early for the prefilter margin")
    max_per_query = job.get("max_per_query", 40)
    if isinstance(max_per_query, bool) or not isinstance(max_per_query, int):
        raise ValueError("job.max_per_query: must be an integer")
    if not 1 <= max_per_query <= 200:
        raise ValueError("job.max_per_query: must be between 1 and 200")
    return {"topic": topic.strip(), "queries": stripped,
            "window": {"after": after.isoformat(), "before": before.isoformat()},
            "max_per_query": max_per_query}


PLAN_FETCHERS = ("auto", "dataapi", "ytdlp")
_PLAN_KEYS = {"topic", "target", "rounds_requested", "window", "max_per_query",
              "fetcher", "stop", "rounds"}


def validate_plan(plan):
    """Validate the agent-maintained multi-round plan (§3.2.1).

    Returns a list of human-readable problems (empty means valid). This file is
    never fed to the pipeline scripts; validating it keeps the refinement trail and
    stopping thresholds from silently drifting.
    """
    problems = []
    if not isinstance(plan, dict):
        return ["plan: must be a JSON object"]
    problems.extend(f"plan: unknown key {key!r}"
                    for key in sorted(set(plan) - _PLAN_KEYS))
    if not isinstance(plan.get("topic"), str) or not plan["topic"].strip():
        problems.append("plan.topic: must be a non-empty string")
    target = plan.get("target")
    if isinstance(target, bool) or not isinstance(target, int) or target < 1:
        problems.append("plan.target: must be an integer >= 1")
    requested = plan.get("rounds_requested")
    if (isinstance(requested, bool) or not isinstance(requested, int)
            or not 1 <= requested <= 5):
        problems.append("plan.rounds_requested: must be an integer 1-5")
    window = plan.get("window")
    if not isinstance(window, dict):
        problems.append("plan.window: must be an object with after/before")
    else:
        after = _parse_date(window.get("after"))
        before = _parse_date(window.get("before"))
        if after is None or before is None:
            problems.append("plan.window: after/before must be YYYY-MM-DD dates")
        elif after > before:
            problems.append("plan.window: after must be <= before")
    per_query = plan.get("max_per_query")
    if (isinstance(per_query, bool) or not isinstance(per_query, int)
            or not 1 <= per_query <= 200):
        problems.append("plan.max_per_query: must be an integer 1-200")
    if plan.get("fetcher") not in PLAN_FETCHERS:
        problems.append("plan.fetcher: must be auto, dataapi, or ytdlp")
    stop = plan.get("stop")
    if not isinstance(stop, dict):
        problems.append("plan.stop: must be an object")
    else:
        max_rounds = stop.get("max_rounds")
        if (isinstance(max_rounds, bool) or not isinstance(max_rounds, int)
                or not 1 <= max_rounds <= 5):
            problems.append("plan.stop.max_rounds: must be an integer 1-5")
        min_new = stop.get("min_new_ids")
        if (isinstance(min_new, bool) or not isinstance(min_new, int)
                or min_new < 0):
            problems.append("plan.stop.min_new_ids: must be an integer >= 0")
    entries = plan.get("rounds")
    if not isinstance(entries, list):
        problems.append("plan.rounds: must be a list")
        return problems
    seen_rounds = set()
    for index, entry in enumerate(entries):
        label = f"plan.rounds[{index}]"
        if not isinstance(entry, dict):
            problems.append(f"{label}: must be an object")
            continue
        number = entry.get("round")
        if isinstance(number, bool) or not isinstance(number, int) or number < 1:
            problems.append(f"{label}.round: must be an integer >= 1")
        elif number in seen_rounds:
            problems.append(f"{label}.round: duplicate round {number}")
        else:
            seen_rounds.add(number)
        queries = entry.get("queries")
        if not isinstance(queries, list) or len(queries) < 3:
            problems.append(f"{label}.queries: must have at least 3 queries")
        else:
            normalized = [q.strip().lower() for q in queries
                          if isinstance(q, str) and q.strip()]
            if len(normalized) != len(queries):
                problems.append(f"{label}.queries: every query must be a non-empty string")
            elif len(set(normalized)) != len(normalized):
                problems.append(f"{label}.queries: queries must be distinct")
        for field in ("new_unique_ids", "gate_passed"):
            value = entry.get(field)
            if (isinstance(value, bool) or not isinstance(value, int) or value < 0):
                problems.append(f"{label}.{field}: must be an integer >= 0")
        gaps = entry.get("source_gaps")
        if not isinstance(gaps, list) or not all(isinstance(g, str) for g in gaps):
            problems.append(f"{label}.source_gaps: must be a list of strings")
        if not isinstance(entry.get("note"), str):
            problems.append(f"{label}.note: must be a string")
    return problems


def normalize_video_id(value):
    """Normalize a YouTube URL or bare ID to an 11-char video ID, else None."""
    if not isinstance(value, str):
        return None
    text = value.strip()
    if _VIDEO_ID.match(text):
        return text
    if "://" not in text and re.match(r"^(www\.|m\.)?(youtube\.com|youtu\.be)/", text):
        text = "https://" + text
    parts = urllib.parse.urlsplit(text)
    host = parts.netloc.lower()
    host = host[4:] if host.startswith("www.") else host
    segments = [seg for seg in parts.path.split("/") if seg]
    if host == "youtu.be":
        candidate = segments[0] if segments else None
    elif host in ("youtube.com", "m.youtube.com", "music.youtube.com"):
        if not segments:
            return None
        if segments[0] == "watch":
            candidate = urllib.parse.parse_qs(parts.query).get("v", [None])[0]
        elif segments[0] in ("shorts", "live", "embed", "v") and len(segments) > 1:
            candidate = segments[1]
        else:
            return None
    else:
        return None
    return candidate if isinstance(candidate, str) and _VIDEO_ID.match(candidate) else None


def _hit_from_object(obj, hits, warnings):
    video_id = normalize_video_id(obj.get("videoId")) or normalize_video_id(obj.get("url"))
    if video_id is None:
        warnings.append(f"ignoring hit without a valid video id: {str(obj)[:80]}")
        return
    hit = {"id": video_id, "url": f"https://www.youtube.com/watch?v={video_id}"}
    for key in ("title", "channel", "views_text", "published_text", "captured_at",
                "snippet"):
        if isinstance(obj.get(key), str):
            hit[key] = obj[key]
    hits.append(hit)


def parse_hits_lines(lines):
    """Parse a hits file (§4.1.1). Returns (hits, failed_reasons, warnings)."""
    hits, failures, warnings = [], [], []
    for raw in lines:
        line = raw.strip()
        if not line:
            continue
        if line.startswith("#"):
            match = re.match(r"#\s*failed:\s*(.*)", line, re.IGNORECASE)
            if match:
                failures.append(match.group(1).strip())
            continue
        if not line.startswith("{"):
            _hit_from_object({"url": line}, hits, warnings)
            continue
        try:
            obj = json.loads(line)
        except json.JSONDecodeError:
            warnings.append(f"ignoring invalid JSON line: {line[:80]}")
            continue
        if isinstance(obj, dict) and "steps" in obj:
            for step in obj.get("steps") or []:
                value = step.get("value") if isinstance(step, dict) else None
                for item in value if isinstance(value, list) else []:
                    if isinstance(item, dict) and ("videoId" in item or "url" in item):
                        _hit_from_object(item, hits, warnings)
        elif isinstance(obj, dict):
            _hit_from_object(obj, hits, warnings)
        else:
            warnings.append(f"ignoring non-object JSON line: {line[:80]}")
    return hits, failures, warnings


def parse_views_text(text):
    """Parse a discovery view string to an int, else None (§4.1.1)."""
    if not isinstance(text, str):
        return None
    value = text.strip()
    if re.fullmatch(r"no views", value, re.IGNORECASE):
        return 0
    match = re.fullmatch(r"([\d,]+)\s+views?", value, re.IGNORECASE)
    if match:
        return int(match.group(1).replace(",", ""))
    match = re.fullmatch(r"(\d+(?:\.\d+)?)\s*([KMB])\s+views?", value, re.IGNORECASE)
    if match:
        scale = {"k": 1_000, "m": 1_000_000, "b": 1_000_000_000}[match.group(2).lower()]
        return int(float(match.group(1)) * scale)
    return None


_RELATIVE = re.compile(
    r"(?:streamed |premiered )?(\d+)\s*"
    r"(seconds?|minutes?|hours?|days?|weeks?|months?|years?|mo|[smhdwy])\s+ago",
    re.IGNORECASE)
_UNIT_ALIASES = {
    "s": "second", "second": "second", "seconds": "second",
    "m": "minute", "minute": "minute", "minutes": "minute",
    "h": "hour", "hour": "hour", "hours": "hour",
    "d": "day", "day": "day", "days": "day",
    "w": "week", "week": "week", "weeks": "week",
    "mo": "month", "month": "month", "months": "month",
    "y": "year", "year": "year", "years": "year",
}
_UNIT_DAYS = {"second": 0, "minute": 0, "hour": 0, "day": 1, "week": 7,
              "month": 31, "year": 366}


def make_date_hint(value, precision, source, captured_at=None):
    """Build a DateHint (§4.1.2) or return None when it cannot be derived."""
    if precision in ("exact", "day"):
        day = _parse_date(value)
        if day is None:
            return None
        iso = day.isoformat()
        return {"value": iso, "precision": precision, "source": source,
                "earliest": iso, "latest": iso}
    if precision != "coarse" or not isinstance(value, str):
        return None
    match = _RELATIVE.search(value)
    captured = _parse_iso_date(captured_at)
    if match is None or captured is None:
        return None
    count, unit = int(match.group(1)), _UNIT_ALIASES[match.group(2).lower()]
    if _UNIT_DAYS[unit] == 0:
        value_day, latest = captured, captured
        earliest = captured - datetime.timedelta(days=1)
    else:
        width = _UNIT_DAYS[unit]
        value_day = (_shift_months(captured, -count) if unit == "month" else
                     _shift_months(captured, -12 * count) if unit == "year" else
                     captured - datetime.timedelta(days=count * width))
        earliest = captured - datetime.timedelta(days=(count + 1) * width)
        latest = captured - datetime.timedelta(days=max(count - 1, 0) * width)
    return {"value": value_day.isoformat(), "precision": "coarse", "source": source,
            "earliest": earliest.isoformat(), "latest": latest.isoformat()}


def prefilter_decision(date_hint, after, before):
    """Return (keep, reason) for the 2a hint pre-filter (§4.2)."""
    after_day, before_day = _parse_date(after), _parse_date(before)
    if after_day is None or before_day is None:
        raise ValueError("prefilter: after/before must be YYYY-MM-DD dates")
    if date_hint is None:
        return (True, None)
    earliest = _parse_date(date_hint.get("earliest"))
    latest = _parse_date(date_hint.get("latest"))
    if earliest is None or latest is None:
        raise ValueError("prefilter: date_hint.earliest/latest must be YYYY-MM-DD")
    margin = datetime.timedelta(days=PREFILTER_MARGIN_DAYS)
    if latest < after_day - margin:
        return (False, "hint_before_window")
    if earliest > before_day + margin:
        return (False, "hint_after_window")
    return (True, None)


def classify_kind(record):
    """Classify a -J record in the exact order of §4.2 2b."""
    live_status = record.get("live_status")
    if live_status == "is_upcoming":
        return "upcoming"
    if live_status == "is_live":
        return "live"
    if live_status == "post_live" or record.get("was_live") is True:
        return "vod"
    if record.get("availability") in ("subscriber_only", "premium_only", "needs_auth",
                                      "private"):
        return "restricted"
    return "video"


def _fold(term):
    return term[:-1] if len(term) >= 4 and term.endswith("s") and not term.endswith("ss") \
        else term


def extract_terms(text):
    """Ordered-unique relevance terms for a text (§4.3.1)."""
    if not isinstance(text, str):
        return []
    terms, seen = [], set()
    for raw in re.findall(r"[a-z0-9+#.]+", text.lower()):
        token = raw.rstrip(".")
        if len(token) < 2 or token in STOPWORDS or not re.search(r"[a-z0-9]", token):
            continue
        term = _fold(token)
        if term not in seen:
            seen.add(term)
            terms.append(term)
    return terms


def _read_source(source):
    if not isinstance(source, (str, os.PathLike)):
        raise TypeError("channels source must be a path or text")
    candidate = os.fspath(source)
    if "\n" not in candidate and os.path.isfile(candidate):
        with open(candidate, encoding="utf-8") as handle:
            return handle.read()
    return candidate


def parse_channels(source):
    """Parse channels.txt (§4.1 source 3). Returns (channels, warnings)."""
    channels, warnings = [], []
    for number, line in enumerate(_read_source(source).splitlines(), 1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        comment = re.search(r"\s#", line)
        body = (line[:comment.start()] if comment else line).strip()
        if not body:
            continue
        parts = body.split()
        channel_id, tags = parts[0], parts[1:]
        if not _CHANNEL_ID.match(channel_id):
            warnings.append(f"line {number}: invalid channel id {channel_id!r}; skipped")
        elif any(tag.startswith("#") or tag != tag.lower() for tag in tags):
            warnings.append(f"line {number}: tags must be lowercase without '#'; skipped")
        else:
            channels.append({"channel_id": channel_id, "tags": tags})
    return channels, warnings


def slugify(text):
    """Lowercase, non-alphanumerics to '-', trimmed, max 48 chars (§7)."""
    return re.sub(r"[^a-z0-9]+", "-", str(text).lower()).strip("-")[:48].rstrip("-")


def _which(name):
    for directory in os.environ.get("PATH", "").split(os.pathsep):
        candidate = os.path.join(directory, name)
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    return None


def resolve_ytdlp():
    """Return the yt-dlp command prefix; exit 3 when unresolvable (§5.2)."""
    env = os.environ.get("YT_DLP")
    path = (env if os.path.isfile(env) else _which(env) or env) if env else None
    if path is None:
        default = os.path.expanduser("~/.local/bin/yt-dlp")
        path = default if os.path.isfile(default) else _which("yt-dlp")
    if path is None:
        print("video-search: yt-dlp not found (set $YT_DLP or install yt-dlp)",
              file=sys.stderr)
        raise SystemExit(EXIT_ENV)
    return [sys.executable, path] if path.endswith(".py") else [path]


def resolve_js_runtime():
    """Resolve a JS runtime as '<name>:<path>' or None (§5.2)."""
    env = os.environ.get("YT_DLP_JS_RUNTIME")
    if env:
        return env
    for name, extra in (("deno", ()), ("node", ()),
                        ("bun", (os.path.expanduser("~/.bun/bin/bun"),))):
        path = _which(name) or next((p for p in extra if os.path.isfile(p)), None)
        if path is not None:
            return f"{name}:{path}"
    return None


def utc_now_iso():
    """Current UTC time as an ISO-8601 'Z' string at second precision."""
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def rfc3339_day_bounds(after, before):
    """Convert inclusive ``YYYY-MM-DD`` bounds to the Data API's exclusive window.

    Returns ``(after + "T00:00:00Z", (before + 1 day) + "T00:00:00Z")`` so the
    half-open interval covers both calendar days. Raises ``ValueError`` when a
    bound is not ``YYYY-MM-DD`` or when ``after`` is later than ``before``.
    """
    after_date = _parse_date(after)
    if after_date is None:
        raise ValueError(f"after: expected YYYY-MM-DD, got {after!r}")
    before_date = _parse_date(before)
    if before_date is None:
        raise ValueError(f"before: expected YYYY-MM-DD, got {before!r}")
    if after_date > before_date:
        raise ValueError(f"after {after} is later than before {before}")
    exclusive_before = before_date + datetime.timedelta(days=1)
    return (after + "T00:00:00Z", exclusive_before.isoformat() + "T00:00:00Z")


def chunked(seq, size):
    """Yield consecutive lists of at most ``size`` items from ``seq``.

    Empty input yields nothing. Raises ``ValueError`` when ``size`` is below 1.
    """
    if size < 1:
        raise ValueError(f"size must be >= 1, got {size!r}")
    batch = []
    for item in seq:
        batch.append(item)
        if len(batch) == size:
            yield batch
            batch = []
    if batch:
        yield batch


# ---- validators -----------------------------------------------------------
_SHAPES = {
    "date_hint": ({"value": "date", "precision": ("enum", PRECISIONS), "source": "str",
                   "earliest": "date", "latest": "date"}, set()),
    "candidate": ({"id": "video_id", "url": "str", "title_hint": "str",
                   "channel_hint": "str", "views_hint": "int",
                   "date_hint": ("date_hint",), "sources": ("sources",)},
                  {"title_hint", "channel_hint", "views_hint", "date_hint"}),
    "verified": ({"id": "video_id", "title": "str", "channel": "str",
                  "channel_id": "str", "upload_date": "upload_date", "timestamp": "int",
                  "view_count": "int", "duration": "int", "description": "str",
                  "kind": ("enum", KINDS), "fetched_at": "iso_z",
                  "sources": ("sources",), "degraded": "bool"},
                 {"channel", "channel_id", "upload_date", "timestamp", "view_count",
                  "duration"}),
    "error": ({"id": "video_id", "error": "str", "fetched_at": "iso_z",
               "sources": ("sources",)}, set()),
    "prefiltered": ({"id": "video_id", "date_hint": ("date_hint",),
                     "reason": ("enum", PREFILTER_REASONS)}, set()),
    "source_summary": ({"source": "str", "queries": "int", "candidates": "int",
                        "status": ("enum", SOURCE_STATUSES), "note": "str"}, {"note"}),
    "result": ({"rank": "int", "id": "video_id", "title": "str", "url": "str",
                "channel": "str", "channel_id": "str", "published": "date",
                "views": "int", "views_per_day": "num", "score": "num",
                "duration_s": "int", "kind": ("enum", KINDS), "description": "str",
                "sources": ("sources",), "degraded": "bool", "fetched_at": "iso_z"},
               {"channel", "channel_id", "views", "duration_s"}),
    "report_job": ({"topic": "str", "window": "object", "generated_from": ("list",)},
                   set()),
    "report_params": ({"min_duration": "int", "min_term_hits": "int",
                       "age_damping": "num", "top": "int"}, set()),
    "report": ({"job": "report_job", "params": "report_params",
                "sources": ("source_list",), "results": ("result_list",),
                "footer": "footer"}, set()),
}
_FOOTER = {
    "out_of_window": ({"id", "upload_date"}, {"id": "video_id", "upload_date": "upload_date"}),
    "unverifiable": ({"id", "reason"}, {"id": "video_id", "reason": "str"}),
    "errors": ({"id", "error"}, {"id": "video_id", "error": "str"}),
    "excluded_kind": ({"id", "kind"}, {"id": "video_id", "kind": ("enum", KINDS)}),
    "too_short": ({"id", "duration"}, {"id": "video_id", "duration": "int"}),
    "filtered_irrelevant": ({"id", "term_hits"}, {"id": "video_id", "term_hits": "int"}),
    "prefiltered": ({"id", "date_hint"}, {"id": "video_id", "date_hint": ("date_hint",)}),
}


def _keys(problems, record, name, required):
    problems.extend(f"{name}.{key}: missing" for key in sorted(required - set(record)))
    problems.extend(f"{name}.{key}: unexpected" for key in sorted(set(record) - required))
    return problems


def _value(problems, label, kind, value):
    if value is None:
        problems.append(f"{label}: must not be null")
    elif isinstance(kind, tuple):
        tag = kind[0]
        if tag == "enum" and value not in kind[1]:
            problems.append(f"{label}: must be one of {', '.join(kind[1])}")
        elif tag == "sources":
            if not isinstance(value, list) or not value:
                problems.append(f"{label}: must be a non-empty list")
            problems.extend(f"{label}: unknown source {s!r}" for s in
                            (value if isinstance(value, list) else []) if s not in SOURCES)
        elif tag == "date_hint":
            problems.extend(f"{label}: {p}" for p in validate_date_hint(value))
        elif tag == "list" and not isinstance(value, list):
            problems.append(f"{label}: must be a list")
        elif tag == "source_list":
            for index, item in enumerate(value if isinstance(value, list) else []):
                problems.extend(f"{label}[{index}]: {p}" for p in validate_source_summary(item))
        elif tag == "result_list":
            for index, item in enumerate(value if isinstance(value, list) else []):
                problems.extend(f"{label}[{index}]: {p}" for p in validate_result_row(item))
        elif tag == "footer":
            _footer(problems, f"{label}", value)
    elif kind == "str" and not isinstance(value, str):
        problems.append(f"{label}: expected string")
    elif kind == "int" and (isinstance(value, bool) or not isinstance(value, int)):
        problems.append(f"{label}: expected integer")
    elif kind == "num" and (isinstance(value, bool) or not isinstance(value, (int, float))):
        problems.append(f"{label}: expected number")
    elif kind == "bool" and not isinstance(value, bool):
        problems.append(f"{label}: expected boolean")
    elif kind == "date" and _parse_date(value) is None:
        problems.append(f"{label}: expected YYYY-MM-DD")
    elif kind == "upload_date" and not (isinstance(value, str) and _UPLOAD_DATE.match(value)):
        problems.append(f"{label}: expected YYYYMMDD")
    elif kind == "iso_z" and not (isinstance(value, str) and _ISO_Z.match(value)):
        problems.append(f"{label}: expected ISO-8601 UTC with Z")
    elif kind == "video_id" and not (isinstance(value, str) and _VIDEO_ID.match(value)):
        problems.append(f"{label}: expected 11-char video id")
    elif kind == "object" and not isinstance(value, dict):
        problems.append(f"{label}: must be an object")
    elif kind in _SHAPES:
        problems.extend(f"{label}: {p}" for p in _shape(value, kind))


def _shape(value, name):
    if not isinstance(value, dict):
        return [f"{name}: must be an object"]
    spec, nullable = _SHAPES[name]
    problems = _keys([], value, name, set(spec))
    for key, kind in spec.items():
        if value.get(key) is None and key in nullable:
            continue
        _value(problems, f"{name}.{key}", kind, value.get(key))
    return problems


def _footer(problems, label, footer):
    if not isinstance(footer, dict):
        problems.append(f"{label}: must be an object")
        return
    _keys(problems, footer, label, set(_FOOTER) | {"below_top"})
    for key, (keys, spec) in _FOOTER.items():
        items = footer.get(key)
        if not isinstance(items, list):
            problems.append(f"{label}.{key}: must be a list")
            continue
        for index, item in enumerate(items):
            if not isinstance(item, dict):
                problems.append(f"{label}.{key}[{index}]: must be an object")
                continue
            _keys(problems, item, f"{label}.{key}[{index}]", keys)
            for field, kind in spec.items():
                _value(problems, f"{label}.{key}[{index}].{field}", kind, item.get(field))
    _value(problems, f"{label}.below_top", "int", footer.get("below_top"))


def validate_date_hint(value):
    return _shape(value, "date_hint")


def validate_candidate_record(value):
    return _shape(value, "candidate")


def validate_verified_record(value):
    return _shape(value, "verified")


def validate_error_record(value):
    return _shape(value, "error")


def validate_prefiltered_record(value):
    return _shape(value, "prefiltered")


def validate_source_summary(value):
    return _shape(value, "source_summary")


def validate_result_row(value):
    return _shape(value, "result")


def validate_report(value):
    return _shape(value, "report")
