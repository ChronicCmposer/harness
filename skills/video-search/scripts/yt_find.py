"""Phase 1 discovery: yt-dlp search, agent hits ingestion, channel RSS, dedupe.

Normative behaviour lives in design §4.1; record shapes and helpers come from
``common.py`` (the only permitted cross-import). Nothing is written except
stdout JSONL, stderr summaries, and an optional ``--summary-out`` file.
"""
import argparse
import datetime
import fcntl
import json
import os
import subprocess
import sys
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

import common
import dataapi
import dataapi_auth

RSS_USER_AGENT = "video-search/1 (+opencode skill)"
RSS_TIMEOUT_SECONDS = 30
YTDLP_TIMEOUT_SECONDS = 180
MAX_SEARCH_PAGES_PER_QUERY = 20
MAX_PLAYLIST_PAGES_PER_CHANNEL = 20
PLAYLIST_PAGE_SIZE = 50
# Curated denylist of tags so broad that a channel must never be selected by one
# of them alone: they match whole unrelated clusters (e.g. true-crime channels
# tagged "documentary/story", interrogation channels tagged "psychology"). Tags
# are folded like job terms before comparison, so `news` is stored here as `new`.
# A topic that is a single generic word exempts that word (see select_channels);
# extend this set when a new broad cluster tag appears in channels.txt.
GENERIC_CHANNEL_TAGS = frozenset({"story", "documentary", "psychology", "new", "case"})
DATAAPI_REMEDY = "set VIDEO_SEARCH_DATAAPI_KEY or run save_playlist.py auth"
# Terminal API/auth reasons that mean "the credential is unusable", not "the
# query failed"; discovery reports these as ``skipped`` (design §4.4).
AUTH_TERMINAL_REASONS = frozenset({
    "missing_credentials", "keyInvalid", "SERVICE_DISABLED", "accessNotConfigured",
    "forbidden", "insufficientPermissions"})
RSS_NAMESPACES = {
    "atom": "http://www.w3.org/2005/Atom",
    "yt": "http://www.youtube.com/xml/schemas/2015",
    "media": "http://search.yahoo.com/mrss/",
}
HINT_FIELDS = ("title_hint", "channel_hint", "views_hint", "date_hint")
SKILL_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def build_parser():
    parser = argparse.ArgumentParser(
        prog="yt_find.py", description="Phase 1 discovery for the video-search skill")
    parser.add_argument("--job", required=True, help="job JSON file")
    parser.add_argument("--web-hits", dest="web_hits", help="web-engine hits file")
    parser.add_argument("--page-hits", dest="page_hits", help="agent browse hits file")
    parser.add_argument("--channels", default=os.path.join(SKILL_DIR, "channels.txt"),
                        help="channel list (default: <skill>/channels.txt)")
    parser.add_argument("--summary-out", dest="summary_out",
                        help="write the source-summary array here")
    parser.add_argument("--rss-base", dest="rss_base",
                        default="https://www.youtube.com/feeds/videos.xml",
                        help="RSS feed base URL (test override: local path)")
    parser.add_argument("--dataapi", dest="dataapi", action="store_true",
                        default=True,
                        help="add YouTube Data API search.list results (default: on)")
    parser.add_argument("--no-dataapi", dest="dataapi", action="store_false",
                        help="disable Data API search discovery")
    parser.add_argument("--dataapi-channels", dest="dataapi_channels",
                        action="store_true", default=True,
                        help="add Data API channel uploads; replaces RSS (default: on)")
    parser.add_argument("--no-dataapi-channels", dest="dataapi_channels",
                        action="store_false",
                        help="disable Data API channel uploads (keep RSS)")
    parser.add_argument("--no-ytdlp", dest="no_ytdlp", action="store_true",
                        help="skip yt-dlp discovery")
    parser.add_argument("--quota-out", dest="quota_out",
                        help="write Data API quota ledger to PATH.find.json")
    return parser


# ---- candidate records ----------------------------------------------------

def _candidate(video_id, source, *, title=None, channel=None, views=None,
               date_hint=None):
    return {"id": video_id,
            "url": f"https://www.youtube.com/watch?v={video_id}",
            "title_hint": title, "channel_hint": channel,
            "views_hint": views, "date_hint": date_hint, "sources": [source]}


def merge_candidate(store, order, candidate):
    """Dedupe by ID: first sighting wins hints, later sightings add sources."""
    existing = store.get(candidate["id"])
    if existing is None:
        store[candidate["id"]] = candidate
        order.append(candidate["id"])
        return
    source = candidate["sources"][0]
    if source not in existing["sources"]:
        existing["sources"].append(source)
    for field in HINT_FIELDS:
        if existing[field] is None and candidate[field] is not None:
            existing[field] = candidate[field]


def _int_or_none(value):
    return value if isinstance(value, int) and not isinstance(value, bool) else None


def _text_or_none(value):
    return value if isinstance(value, str) and value.strip() else None


# ---- source 1: yt-dlp -----------------------------------------------------

def _flat_date_hint(entry):
    timestamp = entry.get("timestamp")
    if isinstance(timestamp, (int, float)) and not isinstance(timestamp, bool):
        day = datetime.datetime.fromtimestamp(
            timestamp, datetime.timezone.utc).date().isoformat()
        return common.make_date_hint(day, "exact", "ytdlp")
    upload_date = entry.get("upload_date")
    if isinstance(upload_date, str) and len(upload_date) == 8 and upload_date.isdigit():
        iso = f"{upload_date[:4]}-{upload_date[4:6]}-{upload_date[6:]}"
        return common.make_date_hint(iso, "day", "ytdlp")
    return None


def _flat_candidate(entry, warnings):
    video_id = common.normalize_video_id(entry.get("id"))
    if video_id is None:
        warnings.append(f"ytdlp: ignoring entry without a valid id: {str(entry)[:80]}")
        return None
    channel = _text_or_none(entry.get("channel")) or _text_or_none(entry.get("uploader"))
    return _candidate(video_id, "ytdlp", title=_text_or_none(entry.get("title")),
                      channel=channel, views=_int_or_none(entry.get("view_count")),
                      date_hint=_flat_date_hint(entry))


def collect_ytdlp(job, runtime, warnings):
    command = common.resolve_ytdlp()
    hits, failures = [], []
    prefixes = (f"ytsearchdate{job['max_per_query']}", f"ytsearch{job['max_per_query']}")  # D24
    prefix = prefixes[0]
    for query in job["queries"]:
        argv = command + (["--js-runtimes", runtime] if runtime else [])
        argv += ["--flat-playlist", "--dump-json", f"{prefix}:{query}"]
        try:
            completed = subprocess.run(argv, capture_output=True, text=True,
                                       timeout=YTDLP_TIMEOUT_SECONDS)
            if (prefix == prefixes[0] and completed.returncode != 0
                    and "Unsupported url scheme" in completed.stderr):
                prefix = prefixes[1]
                print(f"video-search: warning: ytsearchdate unsupported by yt-dlp; falling back to ytsearch for {query}", file=sys.stderr)
                argv[-1] = f"{prefix}:{query}"
                completed = subprocess.run(argv, capture_output=True, text=True,
                                           timeout=YTDLP_TIMEOUT_SECONDS)
        except subprocess.TimeoutExpired:
            failures.append(f"{query}: timed out after {YTDLP_TIMEOUT_SECONDS}s")
            continue
        except OSError as error:
            failures.append(f"{query}: {error}")
            continue
        if completed.returncode != 0:
            reason = next((line for line in reversed(completed.stderr.splitlines())
                           if line.strip()), f"exit {completed.returncode}")
            failures.append(f"{query}: {reason[:200]}")
            continue
        for line in completed.stdout.splitlines():
            if not line.strip():
                continue
            try:
                entry = json.loads(line)
            except json.JSONDecodeError:
                warnings.append(f"ytdlp: ignoring invalid JSON line: {line[:80]}")
                continue
            if isinstance(entry, dict) and (candidate := _flat_candidate(entry, warnings)):
                hits.append(candidate)
    if failures:
        status = "failed" if len(failures) == len(job["queries"]) else "degraded"
        note = "; ".join(failures)
    elif runtime is None:
        status, note = "degraded", "no JavaScript runtime resolved"
    else:
        status, note = "ok", None
    return hits, {"source": "ytdlp", "queries": len(job["queries"]),
                  "candidates": len(hits), "status": status, "note": note}


# ---- sources 2 and 4: agent-provided hits files ---------------------------

def read_lines(path, label):
    """Read a hits file; return None on failure (caller exits 2)."""
    try:
        with open(path, encoding="utf-8") as handle:
            return handle.readlines()
    except OSError as error:
        print(f"video-search: cannot read {label} {path}: {error}", file=sys.stderr)
        return None


def _hit_candidate(hit, source):
    return _candidate(
        hit["id"], source, title=_text_or_none(hit.get("title")),
        channel=_text_or_none(hit.get("channel")),
        views=common.parse_views_text(hit.get("views_text")),
        date_hint=common.make_date_hint(hit["published_text"], "coarse", source,
                                        hit.get("captured_at"))
        if hit.get("published_text") else None)


def collect_hits(lines, source, warnings):
    if lines is None:
        return [], {"source": source, "queries": 0, "candidates": 0,
                    "status": "not_provided", "note": None}
    hits, failures, parse_warnings = common.parse_hits_lines(lines)
    warnings.extend(parse_warnings)
    candidates = [_hit_candidate(hit, source) for hit in hits
                  if hit.get("title") or hit.get("published_text")]
    if not candidates:
        status, note = "failed", "; ".join(failures) if failures else "no valid hits"
    elif failures:
        status, note = "degraded", "; ".join(failures)
    else:
        status, note = "ok", None
    return candidates, {"source": source, "queries": len(hits),
                        "candidates": len(candidates), "status": status, "note": note}


# ---- source 3: channel RSS ------------------------------------------------

def _rss_base_error(base):
    """Return why ``base`` is not a usable RSS base, else None (early guard)."""
    if "://" in base and not base.startswith(("http://", "https://", "file://")):
        return "unsupported scheme"
    if not base.startswith(("http://", "https://", "file://")):
        return None
    try:
        parsed = urllib.parse.urlsplit(base)
        parsed.port  # access forces non-numeric-port validation
    except ValueError as error:
        return str(error)
    if base.startswith(("http://", "https://")) and not parsed.netloc:
        return "no host given"
    return None


def _feed_target(base, channel_id):
    if base.startswith(("http://", "https://")):
        separator = "&" if "?" in base else "?"
        return f"{base}{separator}channel_id={channel_id}"
    path = urllib.parse.urlsplit(base).path if base.startswith("file://") else base
    return os.path.join(path, f"{channel_id}.xml") if os.path.isdir(path) else path


def _read_feed(target):
    if target.startswith(("http://", "https://")):
        request = urllib.request.Request(target,
                                         headers={"User-Agent": RSS_USER_AGENT})
        with urllib.request.urlopen(request, timeout=RSS_TIMEOUT_SECONDS) as response:
            return response.read()
    with open(target, "rb") as handle:
        return handle.read()


def _rss_entry_candidate(entry, feed_title, job_terms, warnings):
    video_id = common.normalize_video_id(
        entry.findtext("yt:videoId", namespaces=RSS_NAMESPACES))
    if video_id is None:
        warnings.append("rss: ignoring entry without a valid video id")
        return None
    title = entry.findtext("atom:title", namespaces=RSS_NAMESPACES)
    description = entry.findtext("media:group/media:description",
                                 default="", namespaces=RSS_NAMESPACES)
    terms = set(common.extract_terms(f"{title or ''} {description or ''}"))
    if not terms & job_terms:
        return None
    published = entry.findtext("atom:published", namespaces=RSS_NAMESPACES)
    date_hint = (common.make_date_hint(published[:10], "exact", "rss")
                 if isinstance(published, str) and len(published) >= 10 else None)
    return _candidate(video_id, "rss", title=_text_or_none(title),
                      channel=_text_or_none(feed_title), date_hint=date_hint)


def collect_rss(channels, job_terms, topic_terms, rss_base, warnings):
    selected = select_channels(channels, job_terms, topic_terms)
    if not selected:
        return [], {"source": "rss", "queries": 0, "candidates": 0,
                    "status": "skipped", "note": "no channel tags matched"}
    candidates, failures = [], []
    for channel in selected:
        target = _feed_target(rss_base, channel["channel_id"])
        try:
            root = ET.fromstring(_read_feed(target))
        except (OSError, ET.ParseError) as error:
            failures.append(f"{channel['channel_id']}: {error}")
            continue
        feed_title = root.findtext("atom:title", namespaces=RSS_NAMESPACES)
        for entry in root.findall("atom:entry", RSS_NAMESPACES):
            candidate = _rss_entry_candidate(entry, feed_title, job_terms, warnings)
            if candidate is not None:
                candidates.append(candidate)
    if len(failures) == len(selected):
        status, note = "failed", "; ".join(failures)
    elif failures:
        status, note = "degraded", "; ".join(failures)
    else:
        status, note = "ok", None
    return candidates, {"source": "rss", "queries": len(selected),
                        "candidates": len(candidates), "status": status, "note": note}


# ---- source 5: Data API search and channel uploads ------------------------

def _is_auth_error(error):
    return error.reason in AUTH_TERMINAL_REASONS or error.code == 401


def _is_terminal_quota(error):
    """A quota exhaustion means stop issuing calls for this phase (design §7)."""
    return error is not None and error.reason in dataapi.QUOTA_REASONS


def _env_search_params():
    region = os.environ.get("VIDEO_SEARCH_REGION") or None
    relevance = os.environ.get("VIDEO_SEARCH_RELEVANCE_LANG") or None
    safe_search = os.environ.get("VIDEO_SEARCH_SAFESEARCH") or "none"
    return region, relevance, safe_search


def _overall_status(outcomes):
    if not outcomes:
        return "failed"
    if all(outcome == "failed" for outcome in outcomes):
        return "failed"
    if any(outcome != "ok" for outcome in outcomes):
        return "degraded"
    return "ok"


def _dataapi_summary(queries, candidates, status, note=None):
    return {"source": "dataapi", "queries": queries, "candidates": candidates,
            "status": status, "note": note}


def collect_dataapi_search(job, auth, warnings, ledger=None):
    """search.list discovery: date-ordered pages, bounded, additive."""
    after, before = job["window"]["after"], job["window"]["before"]
    region, relevance, safe_search = _env_search_params()
    max_per_query = job["max_per_query"]
    candidates, outcomes, notes = [], [], []
    attempted, first_call = 0, True
    halted, halt_reason = False, None

    for query in job["queries"]:
        if halted:
            outcomes.append("failed")
            notes.append(f"{query}: skipped after terminal quota ({halt_reason})")
            continue
        attempted += 1
        per_query, page_token, seen_tokens = [], None, set()
        pages, query_error, truncated = 0, None, False
        while len(per_query) < max_per_query:
            if pages >= MAX_SEARCH_PAGES_PER_QUERY:
                truncated = True
                notes.append(
                    f"{query}: stopped at {MAX_SEARCH_PAGES_PER_QUERY}-page cap")
                break
            params = dataapi.build_search_params(
                query, after, before,
                max_results=max(1, min(50, max_per_query - len(per_query))),
                page_token=page_token, region=region,
                relevance_language=relevance, safe_search=safe_search)
            try:
                payload = dataapi.get_json("search", params, auth, ledger=ledger)
            except dataapi.DataApiError as error:
                if first_call and _is_auth_error(error):
                    reason = error.reason or f"HTTP {error.code}"
                    return [], _dataapi_summary(
                        attempted, 0, "skipped", f"{reason}: {DATAAPI_REMEDY}")
                first_call = False
                query_error = error
                if _is_terminal_quota(error):
                    halted, halt_reason = True, error.reason or f"HTTP {error.code}"
                    warnings.append(
                        f"dataapi: terminal quota ({halt_reason}); "
                        "stopping further search.list calls")
                break
            first_call = False
            for item in payload.get("items") or []:
                candidate = dataapi.parse_search_item(item)
                if candidate is None:
                    warnings.append(
                        "dataapi: skipping non-video or invalid search item")
                    continue
                if len(per_query) < max_per_query:
                    per_query.append(candidate)
            token = payload.get("nextPageToken")
            if len(per_query) >= max_per_query or not token:
                break
            if token in seen_tokens:
                truncated = True
                warnings.append(
                    f"dataapi: repeated page token for {query!r}; stopping")
                notes.append(f"{query}: repeated page token")
                break
            seen_tokens.add(token)
            page_token = token
            pages += 1
        candidates.extend(per_query)
        if query_error is not None:
            reason = query_error.reason or f"HTTP {query_error.code}"
            outcomes.append("degraded" if per_query else "failed")
            notes.append(f"{query}: {reason}")
        elif truncated:
            outcomes.append("degraded")
        else:
            outcomes.append("ok")

    return candidates, _dataapi_summary(
        attempted, len(candidates), _overall_status(outcomes),
        "; ".join(notes) if notes else None)


def _uploads_cache_path():
    return os.path.join(common.cache_dir(), "uploads.json")


def _load_uploads_cache(path, warnings):
    try:
        with open(path, encoding="utf-8") as handle:
            data = json.load(handle)
    except FileNotFoundError:
        return {}
    except (OSError, json.JSONDecodeError) as error:
        warnings.append(f"dataapi: ignoring uploads cache {path}: {error}")
        return {}
    if not isinstance(data, dict):
        warnings.append(f"dataapi: ignoring malformed uploads cache {path}")
        return {}
    return {key: value for key, value in data.items()
            if isinstance(key, str) and isinstance(value, str) and value}


def _write_uploads_cache(path, cache, warnings):
    directory = os.path.dirname(path)
    try:
        os.makedirs(directory, exist_ok=True)
        lock_fd = os.open(f"{path}.lock", os.O_CREAT | os.O_RDWR, 0o600)
    except OSError as error:
        warnings.append(f"dataapi: cannot open uploads cache lock: {error}")
        return
    try:
        try:
            fcntl.flock(lock_fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            warnings.append("dataapi: uploads cache is locked; not updating it")
            return
        temporary = f"{path}.tmp"
        with open(temporary, "w", encoding="utf-8") as handle:
            json.dump(cache, handle, indent=2, sort_keys=True)
            handle.write("\n")
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
    except OSError as error:
        warnings.append(f"dataapi: cannot write uploads cache: {error}")
    finally:
        os.close(lock_fd)


def _resolve_uploads(selected, auth, warnings, ledger):
    """Resolve channel -> uploads playlist cache; returns (cache, fatal, halted)."""
    path = _uploads_cache_path()
    cache = _load_uploads_cache(path, warnings)
    missing = [channel["channel_id"] for channel in selected
               if channel["channel_id"] not in cache]
    changed, first_call, quota_halted = False, True, False
    for batch in common.chunked(missing, 50):
        params = {"part": "contentDetails", "id": ",".join(batch)}
        try:
            payload = dataapi.get_json("channels", params, auth, ledger=ledger)
        except dataapi.DataApiError as error:
            if first_call and _is_auth_error(error):
                return None, f"{error.reason or 'HTTP ' + str(error.code)}: {DATAAPI_REMEDY}", False
            first_call = False
            if _is_terminal_quota(error):
                quota_halted = True
                warnings.append(
                    f"dataapi: terminal quota ({error.reason}); "
                    "stopping further channels.list calls")
                break
            warnings.append(
                f"dataapi: channels.list failed: {error.reason or error.code}")
            continue
        first_call = False
        seen = set()
        for item in payload.get("items") or []:
            if not isinstance(item, dict):
                continue
            channel_id = item.get("id")
            details = item.get("contentDetails")
            related = details.get("relatedPlaylists") if isinstance(details, dict) else None
            uploads = related.get("uploads") if isinstance(related, dict) else None
            if not isinstance(channel_id, str):
                continue
            seen.add(channel_id)
            if isinstance(uploads, str) and uploads:
                if cache.get(channel_id) != uploads:
                    changed = True
                cache[channel_id] = uploads
            else:
                if cache.pop(channel_id, None) is not None:
                    changed = True
                warnings.append(f"dataapi: channel {channel_id} has no uploads playlist")
        for channel_id in batch:
            if channel_id not in seen:
                if cache.pop(channel_id, None) is not None:
                    changed = True
                warnings.append(
                    f"dataapi: channel {channel_id} not returned by channels.list")
    if changed:
        _write_uploads_cache(path, cache, warnings)
    return cache, None, quota_halted


def _folded_channel_tags(channel):
    """Channel tags in the same folded space as job terms (``news`` → ``new``)."""
    return {term for tag in channel["tags"] for term in common.extract_terms(tag)}


def _exempt_generic_tags(topic_terms):
    """Generic tags the topic itself is about.

    A generic word only exempts itself when the topic is that single generic
    concept ("psychology", "news"). A mixed or multi-generic topic
    ("psychology of identity", "case story") must not re-enable a broad cluster.
    """
    terms = set(topic_terms or ())
    if len(terms) == 1 and terms <= GENERIC_CHANNEL_TAGS:
        return terms & GENERIC_CHANNEL_TAGS
    return set()


def select_channels(channels, job_terms, topic_terms=None):
    """Channels selected by a shared tag, but never by a generic tag alone.

    A generic tag such as "story" matches unrelated channel clusters (true
    crime, news). It selects only when the job topic is itself that generic
    concept; tags are folded exactly like job terms.
    """
    suppressed = GENERIC_CHANNEL_TAGS - _exempt_generic_tags(topic_terms)
    return [channel for channel in channels
            if (_folded_channel_tags(channel) & job_terms) - suppressed]


def _window_cutoff(after, margin_days=common.PREFILTER_MARGIN_DAYS):
    """The oldest upload date still worth fetching for an inclusive window."""
    try:
        day = datetime.date.fromisoformat(after)
        return day - datetime.timedelta(days=margin_days)
    except (TypeError, ValueError, OverflowError) as error:
        raise ValueError(
            f"window.after is not a usable YYYY-MM-DD date: {after!r}") from error


def _page_dates(items):
    """Parsed publish dates for a full, well-formed page, else None."""
    if len(items) < PLAYLIST_PAGE_SIZE:
        return None
    days = []
    for item in items:
        content = item.get("contentDetails") if isinstance(item, dict) else None
        published = content.get("videoPublishedAt") if isinstance(content, dict) else None
        if not isinstance(published, str) or len(published) < 10:
            return None
        try:
            days.append(datetime.date.fromisoformat(published[:10]))
        except ValueError:
            return None
    return days


def _is_descending(days):
    return all(earlier >= later for earlier, later in zip(days, days[1:]))


def _page_predates_window(items, cutoff_day):
    """True when a full page is wholly older than the cutoff and time-ordered.

    The stop heuristic assumes ``videoPublishedAt`` order tracks playlist
    insertion order; it is a heuristic, not a guarantee. A partial page, an
    unparseable date, or an out-of-order page disables the stop: recall wins
    over saved calls.
    """
    days = _page_dates(items)
    if days is None or not _is_descending(days):
        return False
    return max(days) < cutoff_day


def _dataapi_candidate(item, job_terms, warnings):
    """Map one playlistItems entry; filter placeholders, terms, and dates."""
    records = dataapi.parse_playlist_items([item], max_results=None)
    if not records:
        return None
    content = item.get("contentDetails") if isinstance(item, dict) else None
    published = content.get("videoPublishedAt") if isinstance(content, dict) else None
    if not isinstance(published, str) or len(published) < 10:
        warnings.append(
            "dataapi: playlist item without contentDetails.videoPublishedAt; skipped")
        return None
    snippet = item.get("snippet") if isinstance(item, dict) else None
    title = snippet.get("title") if isinstance(snippet, dict) else None
    description = snippet.get("description") if isinstance(snippet, dict) else None
    terms = set(common.extract_terms(f"{title or ''} {description or ''}"))
    if not terms & job_terms:
        return None
    return records[0]


def _collect_channel_playlist(channel_id, uploads, job_terms, cutoff_day, auth,
                              warnings, ledger):
    candidates, errors, page_token, seen_tokens = [], [], None, set()
    pages, predating_pages, truncated, quota_halted = 0, 0, False, False
    previous_oldest, reason = None, None
    while True:
        if pages >= MAX_PLAYLIST_PAGES_PER_CHANNEL:
            truncated = True
            reason = f"stopped at {MAX_PLAYLIST_PAGES_PER_CHANNEL}-page cap"
            warnings.append(
                f"dataapi: channel {channel_id} stopped at "
                f"{MAX_PLAYLIST_PAGES_PER_CHANNEL}-page cap; truncation risk")
            break
        params = {"part": "snippet,contentDetails", "playlistId": uploads,
                  "maxResults": PLAYLIST_PAGE_SIZE}
        if page_token:
            params["pageToken"] = page_token
        try:
            payload = dataapi.get_json("playlistItems", params, auth, ledger=ledger)
        except dataapi.DataApiError as error:
            errors.append(error.reason or f"HTTP {error.code}")
            if error.code == 404:
                return ("failed", candidates, True, False,
                        "; ".join(errors))
            if _is_terminal_quota(error):
                quota_halted = True
                warnings.append(
                    f"dataapi: terminal quota ({error.reason}); "
                    f"stopping channel {channel_id} playlistItems.list calls")
            break
        items = payload.get("items") or []
        for item in items:
            candidate = _dataapi_candidate(item, job_terms, warnings)
            if candidate is not None:
                candidates.append(candidate)
        days = _page_dates(items)
        boundary_ordered = (days is not None
                            and (previous_oldest is None or previous_oldest >= days[0]))
        if boundary_ordered and _page_predates_window(items, cutoff_day):
            predating_pages += 1
            if predating_pages >= 2:
                break
        else:
            predating_pages = 0
        previous_oldest = days[-1] if days else None
        token = payload.get("nextPageToken")
        if not token:
            break
        if token in seen_tokens:
            truncated = True
            reason = "repeated page token"
            warnings.append(
                f"dataapi: repeated playlist token for channel {channel_id}; stopping")
            break
        seen_tokens.add(token)
        page_token = token
        pages += 1
    if errors:
        return (("degraded" if candidates else "failed"), candidates, False,
                quota_halted, "; ".join(errors))
    if truncated:
        return "degraded", candidates, False, quota_halted, reason
    return "ok", candidates, False, quota_halted, None


def collect_dataapi_channels(channels, job, auth, warnings, ledger=None):
    """channels.list + playlistItems.list for matched channels (opt-in)."""
    job_terms = _job_terms(job)
    topic_terms = set(common.extract_terms(job["topic"]))
    selected = select_channels(channels, job_terms, topic_terms)
    if not selected:
        return [], _dataapi_summary(0, 0, "skipped", "no channel tags matched")
    if not auth:
        return [], _dataapi_summary(0, 0, "skipped", DATAAPI_REMEDY)
    cutoff_day = _window_cutoff(job["window"]["after"])
    cache, fatal_note, resolve_halted = _resolve_uploads(
        selected, auth, warnings, ledger)
    if fatal_note is not None:
        return [], _dataapi_summary(0, 0, "skipped", fatal_note)

    candidates, outcomes, notes = [], [], []
    failed_ids = set()
    halted = resolve_halted
    for channel in selected:
        channel_id = channel["channel_id"]
        if halted:
            outcomes.append("failed")
            notes.append(f"{channel_id}: skipped after terminal quota")
            continue
        uploads = (cache or {}).get(channel_id)
        if not uploads:
            failed_ids.add(channel_id)
            continue
        outcome, channel_candidates, invalidate, quota_halted, reason = (
            _collect_channel_playlist(
                channel_id, uploads, job_terms, cutoff_day, auth, warnings, ledger))
        candidates.extend(channel_candidates)
        outcomes.append(outcome)
        if quota_halted:
            halted = True
        if invalidate and uploads:
            (cache or {}).pop(channel_id, None)
            _write_uploads_cache(_uploads_cache_path(), cache or {}, warnings)
        if outcome != "ok":
            suffix = f" ({reason})" if reason else ""
            notes.append(f"{channel_id}: {outcome}{suffix}")
    outcomes.extend("failed" for _ in failed_ids)
    if failed_ids and len(outcomes) == len(failed_ids):
        notes.extend(f"{channel_id}: no uploads playlist" for channel_id in failed_ids)
    return candidates, _dataapi_summary(
        0, len(candidates), _overall_status(outcomes),
        "; ".join(notes) if notes else None)


def _merge_dataapi_summaries(search, channel, want_search, want_channels):
    if not want_search and not want_channels:
        return _dataapi_summary(0, 0, "not_provided", "dataapi not requested")
    statuses, notes, candidates, queries = [], [], 0, 0
    if want_search:
        candidates += search["candidates"]
        queries = search["queries"]
        statuses.append(search["status"])
        if search["note"]:
            notes.append(search["note"])
    if want_channels:
        candidates += channel["candidates"]
        statuses.append(channel["status"])
        if channel["note"]:
            notes.append(channel["note"])
    if "failed" in statuses:
        status = "failed"
    elif "degraded" in statuses:
        status = "degraded"
    elif "ok" in statuses:
        status = "ok"
    elif "skipped" in statuses:
        status = "skipped"
    else:
        status = "ok"
    return _dataapi_summary(queries, candidates, status,
                            "; ".join(notes) if notes else None)


# ---- orchestration --------------------------------------------------------

def _load_job(path):
    try:
        with open(path, encoding="utf-8") as handle:
            raw = json.load(handle)
    except OSError as error:
        print(f"video-search: cannot read job {path}: {error}", file=sys.stderr)
        return None
    except json.JSONDecodeError as error:
        print(f"video-search: invalid job JSON {path}: {error}", file=sys.stderr)
        return None
    try:
        return common.parse_job(raw)
    except ValueError as error:
        print(f"video-search: {error}", file=sys.stderr)
        return None


def _job_terms(job):
    terms = []
    for text in [job["topic"], *job["queries"]]:
        terms.extend(common.extract_terms(text))
    return set(terms)


def _load_channels(path, warnings):
    if not os.path.isfile(path):
        warnings.append(f"channels: {path} not found; RSS has no channels")
        return []
    channels, channel_warnings = common.parse_channels(path)
    warnings.extend(channel_warnings)
    return channels


def _write_summary(path, summaries):
    try:
        with open(path, "w", encoding="utf-8") as handle:
            json.dump(summaries, handle, indent=2)
            handle.write("\n")
    except OSError as error:
        print(f"video-search: cannot write summary {path}: {error}", file=sys.stderr)
        return False
    return True


def _print_summaries(summaries):
    for summary in summaries:
        print(json.dumps(summary), file=sys.stderr)


def _emit(candidates, summaries):
    _print_summaries(summaries)
    for candidate in candidates:
        problems = common.validate_candidate_record(candidate)
        if problems:
            print(f"video-search: invalid candidate record: {'; '.join(problems)}",
                  file=sys.stderr)
            return common.EXIT_USAGE
        print(json.dumps(candidate))
    return common.EXIT_OK


def _finish_quota(want_dataapi, quota_out, ledger):
    """Write the phase ledger (when asked), then emit the one quota event.

    The event is emitted exactly once per find phase whenever a Data API path
    was requested and a ledger exists, after any ledger file is written
    (design §7). No Data API path -> no event.
    """
    if ledger is None:
        return
    if quota_out:
        ledger.write(f"{quota_out}.find.json", "find")
    if want_dataapi:
        dataapi.emit_dataapi_quota_event("find", ledger)


def main(argv=None):
    common.require_python()
    args = build_parser().parse_args(argv)

    if (job := _load_job(args.job)) is None:
        return common.EXIT_USAGE

    warnings = []
    page_lines = read_lines(args.page_hits, "page hits") if args.page_hits else None
    web_lines = read_lines(args.web_hits, "web hits") if args.web_hits else None
    if (args.page_hits and page_lines is None) or (args.web_hits and web_lines is None):
        return common.EXIT_USAGE
    rss_base_error = _rss_base_error(args.rss_base)
    if rss_base_error is not None:
        print(f"video-search: invalid --rss-base {args.rss_base!r}: {rss_base_error}",
              file=sys.stderr)
        return common.EXIT_USAGE
    channels = _load_channels(args.channels, warnings)

    want_search, want_channels = args.dataapi, args.dataapi_channels
    auth = None
    if want_search or want_channels:
        auth = dataapi_auth.resolve(mode=None, purpose="discovery")
    ledger = (dataapi.QuotaLedger()
              if (args.quota_out or want_search or want_channels) else None)

    if args.no_ytdlp:
        ytdlp_result = ([], {"source": "ytdlp", "queries": 0, "candidates": 0,
                             "status": "skipped", "note": "disabled by --no-ytdlp"})
    else:
        runtime = common.resolve_js_runtime()
        if runtime is None:
            print("video-search: no JavaScript runtime resolved; yt-dlp is degraded",
                  file=sys.stderr)
        ytdlp_result = collect_ytdlp(job, runtime, warnings)

    job_terms = _job_terms(job)
    topic_terms = set(common.extract_terms(job["topic"]))
    page_result = collect_hits(page_lines, "page", warnings)
    if want_channels:
        rss_result = ([], {"source": "rss", "queries": 0, "candidates": 0,
                           "status": "skipped",
                           "note": "replaced by --dataapi-channels"})
    else:
        rss_result = collect_rss(channels, job_terms, topic_terms,
                                 args.rss_base, warnings)
    web_result = collect_hits(web_lines, "web", warnings)

    if want_search:
        search_candidates, search_summary = collect_dataapi_search(
            job, auth, warnings, ledger)
    else:
        search_candidates, search_summary = [], None
    if want_channels:
        try:
            channel_candidates, channel_summary = collect_dataapi_channels(
                channels, job, auth, warnings, ledger)
        except ValueError as error:
            print(f"video-search: {error}", file=sys.stderr)
            return common.EXIT_USAGE
    else:
        channel_candidates, channel_summary = [], None
    dataapi_summary = _merge_dataapi_summaries(
        search_summary, channel_summary, want_search, want_channels)
    dataapi_result = (search_candidates + channel_candidates, dataapi_summary)

    results = [ytdlp_result, page_result, rss_result, web_result, dataapi_result]

    store, order = {}, []
    for candidates, _summary in results:
        for candidate in candidates:
            merge_candidate(store, order, candidate)
    merged = [store[video_id] for video_id in order]
    summaries = [summary for _candidates, summary in results]

    if ledger is not None:
        _finish_quota(want_search or want_channels, args.quota_out, ledger)

    for warning in warnings:
        print(f"video-search: {warning}", file=sys.stderr)
    if args.summary_out and not _write_summary(args.summary_out, summaries):
        return common.EXIT_USAGE

    if not merged:
        _print_summaries(summaries)
        return common.EXIT_TOTAL_SOURCE_FAILURE
    return _emit(merged, summaries)


if __name__ == "__main__":
    raise SystemExit(main())
