"""YouTube Data API v3 client, mappers, quota ledger, and secret scrubbing.

Stdlib-only (``common`` plus the stdlib allowlist in ``tests/check_rules.py``).
The HTTP layer is injectable through the ``transport`` seam so every test runs
offline; nothing here imports ``save_playlist.py`` or touches the network at
import time. Design references are to ``dev/designs/youtube-data-api.md``.
"""
import concurrent.futures
import dataclasses
import email.utils
import json
import math
import os
import random
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

import common

BASE_URL = "https://www.googleapis.com/youtube/v3"
TIMEOUT_SECONDS = 60
RETRY_STATUSES = frozenset({408, 429, 500, 502, 503, 504})
TRANSIENT_403_REASONS = frozenset({"rateLimitExceeded", "userRateLimitExceeded"})
QUOTA_REASONS = frozenset({"quotaExceeded", "dailyLimitExceeded"})
SEARCH_CALL_LIMIT = 100
UNITS_LIMIT = 10000
VIDEOS_PART = "snippet,contentDetails,statistics,status,liveStreamingDetails"

_ENDPOINTS = {
    "search": "search.list",
    "videos": "videos.list",
    "channels": "channels.list",
    "playlistItems": "playlistItems.list",
}
_ENDPOINT_PHASE = {
    "search.list": "find",
    "channels.list": "find",
    "playlistItems.list": "find",
    "videos.list": "verify",
}
_ENDPOINT_BUCKET = {
    # endpoint -> (bucket, units charged per call)
    "search.list": ("search", 1),
    "channels.list": ("main", 1),
    "playlistItems.list": ("main", 1),
    "videos.list": ("main", 1),
}


# ---- secret scrubbing -----------------------------------------------------

_SECRET_PATTERNS = (
    # key=... query parameter, and X-Goog-Api-Key headers, in any casing.
    (r"(?i)([?&]key=)[^&\s\"']+", r"\1[REDACTED]"),
    (r"(?i)(X-Goog-Api-Key\s*:\s*)\S+", r"\1[REDACTED]"),
    (r"(?i)(Authorization\s*:\s*)(?:Bearer\s+)?\S+", r"\1[REDACTED]"),
    # JSON/key=value pairs for the known secret field names.
    (r"(?i)(\"?(?:access_token|refresh_token|client_secret|api_key|id_token|key)\"?\s*[:=]\s*\"?)[^\"\s,}]+",
     r"\1[REDACTED]"),
)


def _scrub(text):
    """Redact API keys, OAuth tokens, client secrets, and key-bearing URLs."""
    if not isinstance(text, str):
        text = str(text)
    import re  # local: patterns only, keeps the module namespace small

    scrubbed = text
    for pattern, replacement in _SECRET_PATTERNS:
        scrubbed = re.sub(pattern, replacement, scrubbed)
    return scrubbed


# ---- HTTP client ----------------------------------------------------------

def transport(request, timeout):
    """Wrap ``urllib.request.urlopen``; HTTP errors become (status, headers, body)."""
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, response.headers, response.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as error:
        body = error.read().decode("utf-8", "replace")
        return error.code, error.headers, body


def _header(headers, name):
    if headers is None:
        return None
    getter = getattr(headers, "get", None)
    if getter is not None:
        value = getter(name)
        if value is None:
            value = getter(name.lower())
        if value is not None:
            return value
    try:
        for key, value in headers.items():
            if str(key).lower() == name.lower():
                return value
    except (AttributeError, TypeError):
        return None
    return None


def _error_details(status, body):
    """Extract (reason, message) using design §8's fallback order."""
    reason = ""
    message = ""
    data = None
    if body:
        try:
            data = json.loads(body)
        except (ValueError, TypeError):
            data = None
    if isinstance(data, dict):
        error = data.get("error")
        if isinstance(error, dict):
            errors = error.get("errors")
            if isinstance(errors, list) and errors and isinstance(errors[0], dict):
                reason = errors[0].get("reason") or ""
                message = errors[0].get("message") or ""
                reason = reason or errors[0].get("domain") or ""
            reason = (reason or error.get("domain") or error.get("status")
                      or error.get("message") or "")
            message = message or error.get("message") or ""
        elif isinstance(error, str):
            message = error
            reason = error
    return str(reason), _scrub(str(message or f"HTTP {status}"))


def _endpoint_name(path):
    name = str(path).strip("/")
    if name.endswith(".list"):
        return name
    tail = name.rsplit("/", 1)[-1]
    return _ENDPOINTS.get(tail, tail)


def _delay(attempt, retry_after):
    if retry_after is not None:
        return max(0.0, float(retry_after))
    return min(30, 2 ** (attempt - 1)) + random.uniform(0, 1)


def _retry_after(headers):
    value = _header(headers, "Retry-After")
    if value is None:
        return None
    value = str(value).strip()
    try:
        return max(0.0, float(value))
    except ValueError:
        pass
    try:
        when = email.utils.parsedate_to_datetime(value)
    except (TypeError, ValueError):
        return None
    if when is None:
        return None
    try:
        return max(0.0, when.timestamp() - time.time())
    except (OverflowError, OSError, ValueError):
        return None


@dataclasses.dataclass
class DataApiError(Exception):
    """A terminal Data API failure. ``str()`` never leaks a credential."""

    code: int
    reason: str
    message: str

    def __post_init__(self):
        self.message = _scrub(str(self.message))
        Exception.__init__(self, self.message)

    def __str__(self):
        label = self.reason or f"HTTP {self.code}"
        return _scrub(f"{label}: {self.message} (HTTP {self.code})")


def _transport_for(selected):
    return transport if selected is None else selected


def _account_attempt(ledger, endpoint):
    """Count one issued attempt that is a success or a transient to be retried."""
    if ledger is not None:
        ledger.record(endpoint)


def _account_retry(ledger, endpoint):
    """Count one issued transient attempt that will be retried."""
    if ledger is not None:
        ledger.record(endpoint)
        ledger.record_retry()


def _account_error(ledger, endpoint):
    """Count one issued attempt that ends in a terminal error."""
    if ledger is not None:
        ledger.record_error(endpoint)


def get_json(path, params, auth, *, attempts=4, transport=None,
             clock=time.monotonic, sleep=time.sleep, ledger=None):
    """GET a Data API resource, retrying transient failures, and parse JSON.

    When ``ledger`` is supplied this call owns per-attempt quota accounting
    (design §7, Amendment 1): every issued attempt is one ``record`` (success or
    retried transient) or one ``record_error`` (terminal failure), and each
    retried attempt also calls ``record_retry``. Callers must not double-count.
    """
    send = _transport_for(transport)
    auth = auth or {}
    kind, value = auth.get("kind"), auth.get("value")
    if kind == "key" and value:
        headers = {"Accept": "application/json", "X-Goog-Api-Key": str(value)}
    elif kind == "bearer" and value:
        headers = {"Accept": "application/json", "Authorization": f"Bearer {value}"}
    else:
        raise DataApiError(0, "missing_credentials", "no usable Data API credential")

    query = urllib.parse.urlencode(
        {key: item for key, item in (params or {}).items() if item is not None})
    url = f"{BASE_URL}/{str(path).lstrip('/')}"
    if query:
        url = f"{url}?{query}"
    request = urllib.request.Request(url, headers=headers, method="GET")
    endpoint = _endpoint_name(path)
    phase = _ENDPOINT_PHASE.get(endpoint, "verify")

    attempt = 1
    while True:
        try:
            status, response_headers, body = send(request, TIMEOUT_SECONDS)
        except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as error:
            reason = type(error).__name__
            if attempt >= attempts:
                _account_error(ledger, endpoint)
                raise DataApiError(0, reason, _scrub(str(error))) from error
            _account_retry(ledger, endpoint)
            emit_dataapi_retry_event(phase, endpoint, attempt, 0, reason)
            sleep(_delay(attempt, None))
            attempt += 1
            continue

        status = int(status)
        reason, message = _error_details(status, body)
        transient = status in RETRY_STATUSES or (
            status == 403 and reason in TRANSIENT_403_REASONS)
        if transient:
            if attempt >= attempts:
                _account_error(ledger, endpoint)
                raise DataApiError(status, reason, message)
            retry_after = _retry_after(response_headers)
            _account_retry(ledger, endpoint)
            emit_dataapi_retry_event(phase, endpoint, attempt, status, reason)
            sleep(_delay(attempt, retry_after))
            attempt += 1
            continue

        if not 200 <= status < 300:
            _account_error(ledger, endpoint)
            raise DataApiError(status, reason or f"HTTP{status}", message)

        try:
            data = json.loads(body) if body else None
        except (ValueError, TypeError) as error:
            _account_error(ledger, endpoint)
            raise DataApiError(status, "invalid_json",
                               _scrub(f"malformed JSON: {error}")) from error
        if not isinstance(data, dict):
            _account_error(ledger, endpoint)
            raise DataApiError(status, "invalid_response",
                               "response body was not a JSON object")
        if "error" in data:
            _account_error(ledger, endpoint)
            error_reason, error_message = _error_details(status, body)
            error = data.get("error")
            code = error.get("code") if isinstance(error, dict) else status
            raise DataApiError(code if isinstance(code, int) else status,
                               error_reason or "api_error", error_message)
        _account_attempt(ledger, endpoint)
        return data


# ---- pure mappers ---------------------------------------------------------

def parse_iso8601_duration(text):
    """Return a YouTube ISO-8601 duration as seconds, or None when unparseable."""
    if not isinstance(text, str) or not text:
        return None
    import re

    match = re.fullmatch(r"P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?", text)
    if match is None or all(part is None for part in match.groups()):
        return None
    days, hours, minutes, seconds = (int(part) if part is not None else 0
                                     for part in match.groups())
    total = days * 86400 + hours * 3600 + minutes * 60 + seconds
    return total


def build_search_params(query, after, before, *, max_results, page_token=None,
                        region=None, relevance_language=None, safe_search="none"):
    """Build a ``search.list`` parameter dict for an inclusive day window."""
    published_after, published_before = common.rfc3339_day_bounds(after, before)
    params = {"part": "snippet", "q": query, "type": "video", "order": "date"}
    if max_results is not None:
        params["maxResults"] = min(50, max_results)
    params["publishedAfter"] = published_after
    params["publishedBefore"] = published_before
    if safe_search is not None:
        params["safeSearch"] = safe_search
    if region:
        params["regionCode"] = region
    if relevance_language:
        params["relevanceLanguage"] = relevance_language
    if page_token:
        params["pageToken"] = page_token
    return params


def _dict(value):
    return value if isinstance(value, dict) else {}


def _video_url(video_id):
    return f"https://www.youtube.com/watch?v={video_id}"


def parse_search_item(item):
    """Map one ``search.list`` result to a CandidateRecord, or None."""
    if not isinstance(item, dict):
        return None
    identifier = item.get("id")
    if not isinstance(identifier, dict):
        return None
    if identifier.get("kind") != "youtube#video":
        return None
    video_id = common.normalize_video_id(identifier.get("videoId"))
    if video_id is None:
        return None
    snippet = _dict(item.get("snippet"))
    published = snippet.get("publishedAt")
    date_hint = (common.make_date_hint(published[:10], "exact", "dataapi")
                 if isinstance(published, str) and len(published) >= 10 else None)
    return {"id": video_id, "url": _video_url(video_id),
            "title_hint": snippet.get("title"), "channel_hint": snippet.get("channelTitle"),
            "views_hint": None, "date_hint": date_hint, "sources": ["dataapi"]}


def parse_playlist_items(items, *, max_results):
    """Map ``playlistItems.list`` items, skipping placeholders/invalid IDs."""
    records = []
    for item in items or []:
        if not isinstance(item, dict):
            continue
        snippet = _dict(item.get("snippet"))
        title = snippet.get("title")
        if title in ("Private video", "Deleted video"):
            continue
        content = _dict(item.get("contentDetails"))
        video_id = common.normalize_video_id(content.get("videoId"))
        if video_id is None:
            continue
        published = content.get("videoPublishedAt")
        date_hint = (common.make_date_hint(published[:10], "exact", "dataapi")
                     if isinstance(published, str) and len(published) >= 10 else None)
        records.append({"id": video_id, "url": _video_url(video_id),
                        "title_hint": title, "channel_hint": snippet.get("channelTitle"),
                        "views_hint": None, "date_hint": date_hint,
                        "sources": ["dataapi"]})
        if max_results is not None and len(records) >= max_results:
            break
    return records


def _published_epoch(value):
    if not isinstance(value, str) or len(value) < 19:
        return None
    try:
        parsed = time.strptime(value[:19] + "Z", "%Y-%m-%dT%H:%M:%SZ")
    except ValueError:
        return None
    wall = (parsed.tm_year, parsed.tm_mon, parsed.tm_mday, parsed.tm_hour,
            parsed.tm_min, parsed.tm_sec, 0, 0, 0)
    try:
        return int(time.mktime(wall) - time.timezone)
    except (OverflowError, OSError, ValueError):
        return None


def _upload_date(value):
    if not isinstance(value, str) or len(value) < 10:
        return None
    try:
        return time.strftime("%Y%m%d", time.strptime(value[:10], "%Y-%m-%d"))
    except ValueError:
        return None


def _view_count(video_id, statistics):
    if not isinstance(statistics, dict) or "viewCount" not in statistics:
        return None
    raw = statistics.get("viewCount")
    try:
        return int(str(raw))
    except (TypeError, ValueError):
        print(f"video-search: {video_id}: non-numeric viewCount {raw!r}", file=sys.stderr)
        return None


def classify_dataapi_kind(item):
    """Classify a video resource through ``common.classify_kind`` plus region check."""
    snippet = _dict(item.get("snippet"))
    content = _dict(item.get("contentDetails"))
    detail = (item.get("liveStreamingDetails")
              if isinstance(item.get("liveStreamingDetails"), dict) else {})
    status = _dict(item.get("status"))

    synthesized = {}
    live = snippet.get("liveBroadcastContent")
    if live == "upcoming":
        synthesized["live_status"] = "is_upcoming"
    elif live == "live":
        synthesized["live_status"] = "is_live"
    elif detail.get("actualStartTime"):
        synthesized["was_live"] = True
    rating = _dict(content.get("contentRating"))
    if rating.get("ytRating") == "ytAgeRestricted":
        synthesized["availability"] = "needs_auth"
    if status.get("privacyStatus") == "private":
        synthesized["availability"] = "private"

    kind = common.classify_kind(synthesized)

    region = os.environ.get("VIDEO_SEARCH_REGION")
    restriction = (content.get("regionRestriction")
                   if isinstance(content.get("regionRestriction"), dict) else None)
    if region and restriction is not None:
        blocked = restriction.get("blocked")
        allowed = restriction.get("allowed")
        is_blocked = isinstance(blocked, list) and region in blocked
        is_disallowed = "allowed" in restriction and region not in (allowed or [])
        if is_blocked or is_disallowed:
            kind = "restricted"
            print(f"video-search: {item.get('id')}: region-restricted for {region}",
                  file=sys.stderr)
    return kind


def parse_videos(items, sources_by_id):
    """Map ``videos.list`` items to VerifiedRecord/ErrorRecord per design §5.3."""
    records = []
    for item in items or []:
        if not isinstance(item, dict):
            continue
        video_id = item.get("id")
        if not isinstance(video_id, str) or not video_id:
            continue
        sources = sources_by_id.get(video_id, ["dataapi"])
        status = _dict(item.get("status"))
        upload_status = status.get("uploadStatus", "processed")
        if upload_status != "processed":
            records.append({"id": video_id,
                            "error": f"videos.list uploadStatus={upload_status}",
                            "fetched_at": common.utc_now_iso(), "sources": sources})
            continue
        snippet = _dict(item.get("snippet"))
        content = _dict(item.get("contentDetails"))
        statistics = _dict(item.get("statistics"))
        published = snippet.get("publishedAt")
        records.append({
            "id": video_id,
            "title": snippet.get("title") or "",
            "channel": snippet.get("channelTitle"),
            "channel_id": snippet.get("channelId"),
            "upload_date": _upload_date(published),
            "timestamp": _published_epoch(published),
            "view_count": _view_count(video_id, statistics),
            "duration": parse_iso8601_duration(content.get("duration")),
            "description": snippet.get("description") or "",
            "kind": classify_dataapi_kind(item),
            "fetched_at": common.utc_now_iso(),
            "sources": sources,
            "degraded": False,
        })
    return records


def _error_record(video_id, sources_by_id, message):
    return {"id": video_id, "error": _scrub(str(message)),
            "fetched_at": common.utc_now_iso(),
            "sources": sources_by_id.get(video_id, ["dataapi"])}


def fetch_videos(ids, sources_by_id, auth, *, jobs, cache, ledger=None):
    """Fetch ``videos.list`` in ≤50-ID batches, returning records in input order.

    ``ledger`` is forwarded to every ``get_json`` call, which owns per-attempt
    accounting (Amendment 1); cached ids issue no call and record nothing.
    """
    requested = [str(video_id) for video_id in ids]
    if not requested:
        return []

    records = {}
    pending = []
    for video_id in requested:
        cached = cache.get(video_id, "dataapi") if cache is not None else None
        if isinstance(cached, dict) and cached.get("id") == video_id:
            records[video_id] = _adopt_sources(cached, video_id, sources_by_id)
        else:
            pending.append(video_id)
    batches = list(common.chunked(pending, 50)) if pending else []
    workers = max(1, min(int(jobs or 1), math.ceil(len(requested) / 50), 4))
    stop = threading.Event()
    stop_message = {}

    def run_batch(batch):
        if stop.is_set():
            message = stop_message.get("message", "quota exhausted; batch not attempted")
            return {video_id: _error_record(video_id, sources_by_id, message)
                    for video_id in batch}
        params = {"part": VIDEOS_PART, "id": ",".join(batch)}
        try:
            body = get_json("videos", params, auth, ledger=ledger)
        except DataApiError as error:
            if error.reason in QUOTA_REASONS:
                stop_message["message"] = str(error)
                stop.set()
            return {video_id: _error_record(video_id, sources_by_id, str(error))
                    for video_id in batch}
        mapped = {}
        items = body.get("items") if isinstance(body, dict) else None
        for record in parse_videos(items if isinstance(items, list) else [], sources_by_id):
            if record.get("id") in batch:
                mapped[record["id"]] = record
        for video_id in batch:
            mapped.setdefault(video_id, _error_record(
                video_id, sources_by_id,
                "not returned by videos.list (deleted, private, or unavailable)"))
        return mapped

    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as executor:
        for mapped in executor.map(run_batch, batches):
            for video_id, record in mapped.items():
                records[video_id] = record

    for video_id in requested:
        records.setdefault(video_id, _error_record(
            video_id, sources_by_id,
            "not returned by videos.list (deleted, private, or unavailable)"))
        record = records[video_id]
        if (cache is not None and "error" not in record
                and not record.get("degraded")):
            cache.put(record, "dataapi")
    return [records[video_id] for video_id in requested]


def _adopt_sources(cached, video_id, sources_by_id):
    """Return a cache hit refreshed to the CURRENT candidate sources (§5.3, D4)."""
    record = dict(cached)
    current = sources_by_id.get(video_id)
    if current is not None:
        record["sources"] = list(current)
    return record


# ---- quota ledger and events ---------------------------------------------

class QuotaLedger:
    """Thread-safe per-phase quota counters, written once at phase end."""

    def __init__(self):
        self._lock = threading.Lock()
        self._endpoints = {}
        self._retries = 0

    def _entry(self, endpoint):
        entry = self._endpoints.get(endpoint)
        if entry is None:
            entry = {"calls": 0, "units": 0, "errors": 0}
            bucket, unit_cost = _ENDPOINT_BUCKET.get(endpoint, ("main", 1))
            entry["_bucket"] = bucket
            entry["_unit_cost"] = unit_cost
            self._endpoints[endpoint] = entry
        return entry

    def record(self, endpoint, units=None):
        with self._lock:
            entry = self._entry(endpoint)
            cost = entry["_unit_cost"] if units is None else units
            entry["calls"] += 1
            entry["units"] += cost

    def record_error(self, endpoint, units=None):
        with self._lock:
            entry = self._entry(endpoint)
            cost = entry["_unit_cost"] if units is None else units
            entry["calls"] += 1
            entry["units"] += cost
            entry["errors"] += 1

    def record_retry(self):
        with self._lock:
            self._retries += 1

    def snapshot(self, phase):
        with self._lock:
            endpoints = {}
            search_calls = 0
            main_units = 0
            attempts = 0
            for name, entry in self._endpoints.items():
                endpoints[name] = {"calls": entry["calls"], "units": entry["units"],
                                   "errors": entry["errors"]}
                attempts += entry["calls"]
                if entry["_bucket"] == "search":
                    search_calls += entry["calls"]
                else:
                    main_units += entry["units"]
            return {"phase": phase, "generated_at": common.utc_now_iso(),
                    "buckets": {"search": {"calls": search_calls,
                                           "limit": SEARCH_CALL_LIMIT},
                                "main": {"units": main_units, "limit": UNITS_LIMIT}},
                    "endpoints": endpoints, "attempts": attempts,
                    "retries": self._retries}

    def write(self, path, phase):
        snapshot = self.snapshot(phase)
        directory = os.path.dirname(str(path))
        if directory:
            os.makedirs(directory, exist_ok=True)
        temporary = f"{path}.tmp"
        with open(temporary, "w", encoding="utf-8") as handle:
            json.dump(snapshot, handle)
            handle.write("\n")
            handle.flush()
            os.fsync(handle.fileno())
        os.replace(temporary, path)
        return snapshot


def emit_dataapi_quota_event(phase, ledger):
    snapshot = ledger.snapshot(phase)
    event = {"event": "dataapi_quota", "phase": phase,
             "search_calls": snapshot["buckets"]["search"]["calls"],
             "units": snapshot["buckets"]["main"]["units"],
             "search_limit": SEARCH_CALL_LIMIT, "units_limit": UNITS_LIMIT}
    print(json.dumps(event), file=sys.stderr)


def emit_dataapi_retry_event(phase, endpoint, attempt, status, reason):
    event = {"event": "dataapi_retry", "phase": phase, "endpoint": endpoint,
             "attempt": attempt, "status": status, "reason": _scrub(str(reason))}
    print(json.dumps(event), file=sys.stderr)
