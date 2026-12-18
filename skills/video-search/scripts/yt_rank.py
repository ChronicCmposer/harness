#!/usr/bin/env python3
"""Phase 3: filter, relevance gate, rank, report, channel suggestions (design §4.3, §4.4).

Reads verified/error JSONL plus the job, places every record in exactly one
bucket (errors → unverifiable → out_of_window → excluded_kind → too_short →
filtered_irrelevant → ranked), scores survivors by ``views × channel_weight /
(age_days + k)`` and writes a ``Report`` (JSON canonical, Markdown optional).
"""
import argparse
import datetime
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import common  # noqa: E402

EXCLUDED_KINDS = ("upcoming", "live", "restricted")
SECONDS_PER_DAY = 86400
DESCRIPTION_LIMIT = 300
TAG_LIMIT = 5
FOOTER_KEYS = ("out_of_window", "unverifiable", "errors", "excluded_kind",
               "too_short", "filtered_irrelevant")
UTC = datetime.timezone.utc


def build_parser():
    parser = argparse.ArgumentParser(prog="yt_rank.py",
                                     description="Filter, rank, and report verified videos.")
    parser.add_argument("--in", dest="input", required=True, metavar="verified.jsonl")
    parser.add_argument("--job", required=True, metavar="job.json")
    parser.add_argument("--prefiltered", metavar="prefiltered.jsonl")
    parser.add_argument("--sources", metavar="sources.json")
    parser.add_argument("--min-duration", type=int, default=60, metavar="60")
    parser.add_argument("--min-term-hits", type=int, default=2, metavar="2")
    parser.add_argument("--age-damping", type=float, default=2.0, metavar="2.0")
    parser.add_argument("--channel-weight", metavar="weights.txt")
    parser.add_argument("--top", type=int, default=8, metavar="8")
    parser.add_argument("--format", choices=("json", "md"), default="json")
    parser.add_argument("--channels-out", metavar="suggestions.txt")
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    generated_from = [args.input] + [path for path in (args.prefiltered, args.sources)
                                     if path is not None]
    try:
        job = _read_job(args.job)
        records = _read_records(args.input)
        prefiltered = _read_prefiltered(args.prefiltered)
        sources = _read_sources(args.sources)
        weights = _read_weights(args.channel_weight)
        params = _read_params(args)
        report = build_report(job, records, prefiltered, sources, weights, params,
                              generated_from)
        problems = common.validate_report(report)
        if problems:
            raise ValueError(f"internal report invalid: {problems[0]}")
        if args.channels_out:
            _write_suggestions(args.channels_out, report["results"], job)
    except (OSError, ValueError) as error:
        print(f"video-search: {error}", file=sys.stderr)
        return common.EXIT_USAGE
    _emit(report, args.format)
    return common.EXIT_OK


# ---- input parsing (boundary: everything below is trusted) ------------------
def _read_json(path):
    with open(path, encoding="utf-8") as handle:
        try:
            return json.load(handle)
        except json.JSONDecodeError as error:
            raise ValueError(f"{path}: invalid JSON: {error}") from error

def _read_lines(path):
    with open(path, encoding="utf-8") as handle:
        return [line for line in (raw.strip() for raw in handle) if line]

def _read_jsonl(path, validate):
    items = []
    for number, line in enumerate(_read_lines(path), 1):
        try:
            item = json.loads(line)
        except json.JSONDecodeError as error:
            raise ValueError(f"{path}:{number}: invalid JSON: {error}") from error
        problems = validate(item)
        if problems:
            raise ValueError(f"{path}:{number}: {problems[0]}")
        items.append(item)
    return items


def _read_job(path):
    try:
        return common.parse_job(_read_json(path))
    except ValueError as error:
        raise ValueError(f"{path}: {error}") from error


def _read_records(path):
    def validate(record):
        if isinstance(record, dict) and "error" in record:
            return common.validate_error_record(record)
        return common.validate_verified_record(record)
    return _read_jsonl(path, validate)


def _read_prefiltered(path):
    if path is None:
        return []
    return [{"id": record["id"], "date_hint": record["date_hint"]}
            for record in _read_jsonl(path, common.validate_prefiltered_record)]


def _read_sources(path):
    if path is None:
        return []
    items = _read_json(path)
    if not isinstance(items, list):
        raise ValueError(f"{path}: must be a JSON array of source summaries")
    for index, item in enumerate(items):
        problems = common.validate_source_summary(item)
        if problems:
            raise ValueError(f"{path}: item {index}: {problems[0]}")
    return items


def _read_weights(path):
    if path is None:
        return {}
    weights = {}
    for number, line in enumerate(_read_lines(path), 1):
        if line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) != 2:
            raise ValueError(f"{path}:{number}: expected '<channel_id> <float>'")
        try:
            weights[parts[0]] = float(parts[1])
        except ValueError as error:
            raise ValueError(f"{path}:{number}: weight must be a number") from error
    return weights


def _read_params(args):
    for name, value in (("--min-duration", args.min_duration),
                        ("--min-term-hits", args.min_term_hits),
                        ("--age-damping", args.age_damping)):
        if not math.isfinite(value) or value < 0:
            raise ValueError(f"{name} must be a finite number >= 0")
    if args.top < 1:
        raise ValueError("--top must be >= 1")
    return {"min_duration": args.min_duration, "min_term_hits": args.min_term_hits,
            "age_damping": args.age_damping, "top": args.top}


# ---- ranking ---------------------------------------------------------------
def build_report(job, records, prefiltered, sources, weights, params, generated_from):
    footer = {key: [] for key in FOOTER_KEYS}
    footer["prefiltered"] = prefiltered
    footer["below_top"] = 0
    context = {"job": job, "job_terms": _job_terms(job), "params": params,
               "window": _window_bounds(job)}
    candidates = []
    for record in records:
        bucket, item, row = _place(record, context, weights)
        if bucket is None:
            candidates.append(row)
        else:
            footer[bucket].append(item)
    candidates.sort(key=lambda row: (-row["score"], -_sortable_views(row),
                                    row["record"]["id"]))
    top = params["top"]
    footer["below_top"] = max(0, len(candidates) - top)
    results = [_result_row(rank, row) for rank, row in enumerate(candidates[:top], 1)]
    return {"job": {"topic": job["topic"], "window": job["window"],
                    "generated_from": generated_from},
            "params": params, "sources": sources, "results": results, "footer": footer}


def _window_bounds(job):
    return (int(job["window"]["after"].replace("-", "")),
            int(job["window"]["before"].replace("-", "")))


def _job_terms(job):
    terms, seen = [], set()
    for text in [job["topic"], *job["queries"]]:
        for term in common.extract_terms(text):
            if term not in seen:
                seen.add(term)
                terms.append(term)
    return terms


def _place(record, context, weights):
    """Return (bucket, footer_item, row): exactly one of bucket/row is non-None."""
    if "error" in record:
        return ("errors", {"id": record["id"], "error": record["error"]}, None)
    upload_date = record.get("upload_date")
    if upload_date is None:
        return ("unverifiable", {"id": record["id"], "reason": "missing upload_date"},
                None)
    after, before = context["window"]
    if not after <= int(upload_date) <= before:
        return ("out_of_window", {"id": record["id"], "upload_date": upload_date}, None)
    if record["kind"] in EXCLUDED_KINDS:
        return ("excluded_kind", {"id": record["id"], "kind": record["kind"]}, None)
    duration = record.get("duration")
    if (context["params"]["min_duration"] > 0 and duration is not None
            and duration < context["params"]["min_duration"]):
        return ("too_short", {"id": record["id"], "duration": duration}, None)
    term_hits = _term_hits(record, context["job_terms"])
    if not _passes_relevance(record, context, term_hits):
        return ("filtered_irrelevant", {"id": record["id"], "term_hits": term_hits}, None)
    score, views_per_day = _score(record, weights, context["params"]["age_damping"])
    return (None, None, {"record": record, "score": score,
                         "views_per_day": views_per_day})


def _term_hits(record, job_terms):
    text = f"{record['title']} {record['description']}"
    return len(set(job_terms) & set(common.extract_terms(text)))


def _passes_relevance(record, context, term_hits):
    if term_hits >= context["params"]["min_term_hits"]:
        return True
    text = f"{record['title']} {record['description']}".lower()
    if context["job"]["topic"].lower() in text:
        return True
    return len(set(record["sources"])) >= 2


def _score(record, weights, damping):
    fetched_at = _parse_iso(record["fetched_at"])
    published_at = _published_at(record)
    age_days = max(0.0, (fetched_at - published_at).total_seconds() / SECONDS_PER_DAY)
    views = record.get("view_count") or 0
    weight = weights.get(record.get("channel_id"), 1.0)
    denominator = age_days + damping
    score = views * weight / denominator if denominator > 0 else 0.0
    return score, views / max(age_days, 1.0)


def _parse_iso(value):
    return datetime.datetime.strptime(value, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=UTC)


def _published_at(record):
    timestamp = record.get("timestamp")
    if timestamp is not None:
        return datetime.datetime.fromtimestamp(timestamp, UTC)
    uploaded = datetime.datetime.strptime(record["upload_date"], "%Y%m%d")
    return uploaded.replace(tzinfo=UTC)


def _sortable_views(row):
    views = row["record"].get("view_count")
    return -1 if views is None else views


def _result_row(rank, row):
    record = row["record"]
    upload_date = record["upload_date"]
    return {"rank": rank, "id": record["id"], "title": record["title"],
            "url": f"https://www.youtube.com/watch?v={record['id']}",
            "channel": record.get("channel"), "channel_id": record.get("channel_id"),
            "published": (f"{upload_date[:4]}-{upload_date[4:6]}-{upload_date[6:]}"),
            "views": record.get("view_count"),
            "views_per_day": round(row["views_per_day"], 1),
            "score": round(row["score"], 1), "duration_s": record.get("duration"),
            "kind": record["kind"], "description": _summary(record["description"]),
            "sources": list(record["sources"]), "degraded": bool(record["degraded"]),
            "fetched_at": record["fetched_at"]}


def _summary(description):
    text = (description or "").strip()
    if not text:
        return "unknown"
    out, ends, index = [], 0, 0
    while index < len(text):
        char = text[index]
        if char in "\r\n":
            if out and out[-1] != " ":
                out.append(" ")
            ends += 1
            index += 1
        elif char in ".!?" and index + 1 < len(text) and text[index + 1] == " ":
            out.extend((char, " "))
            ends += 1
            index += 2
        else:
            out.append(char)
            index += 1
        if ends == 2:
            break
    summary = "".join(out).strip()
    return summary if len(summary) <= DESCRIPTION_LIMIT else summary[:297] + "..."


# ---- output ----------------------------------------------------------------
def _emit(report, fmt):
    if fmt == "json":
        print(json.dumps(report, indent=2))
        return
    print(_render_markdown(report))


def _render_markdown(report):
    lines = [f"# {report['job']['topic']}", "",
             "| rank | title | channel | published | views | views/day | duration | flags |",
             "|---:|---|---|---|---:|---:|---:|---|"]
    for row in report["results"]:
        lines.append(
            f"| {row['rank']} | [{_cell(row['title'])}]({row['url']}) | "
            f"{_cell(row['channel'] or 'unknown')} | {row['published']} | "
            f"{_views(row['views'])} | {row['views_per_day']} | "
            f"{_duration(row['duration_s'])} | {_flags(row)} |")
    lines += ["", "## Sources"]
    if not report["sources"]:
        lines.append("- none")
    for source in report["sources"]:
        note = f" — {source['note']}" if source.get("note") else ""
        lines.append(f"- {source['source']}: {source['status']} — "
                     f"{source['candidates']} candidates{note}")
    lines += ["", "## Footer"]
    for key, value in report["footer"].items():
        if key == "below_top" and value:
            lines.append(f"- below_top: {value}")
        elif key != "below_top" and value:
            lines.append(f"- {key}: {len(value)}")
    return "\n".join(lines)


def _cell(value):
    return str(value).replace("|", "\\|")


def _views(views):
    return "unknown" if views is None else str(views)


def _duration(seconds):
    return "unknown" if seconds is None else f"{seconds // 60}:{seconds % 60:02d}"


def _flags(row):
    flags = ["vod"] if row["kind"] == "vod" else []
    if row["degraded"]:
        flags.append("degraded")
    return ",".join(flags)


def _write_suggestions(path, rows, job):
    tags = _top_tags(job)
    slug = common.slugify(job["topic"])
    newest = max((row["fetched_at"] for row in rows), default=None)
    added = newest[:10] if newest else "unknown"
    seen, lines = set(), []
    for row in rows:
        channel_id = row["channel_id"]
        if channel_id is None or channel_id in seen:
            continue
        seen.add(channel_id)
        name = row["channel"] or "unknown"
        lines.append(" ".join([channel_id, *tags]) +
                     f"  # {name} — added {added} from {slug}")
    with open(path, "w", encoding="utf-8") as handle:
        handle.write("".join(line + "\n" for line in lines))


def _top_tags(job):
    counts, first = {}, {}
    for text in [job["topic"], *job["queries"]]:
        for word in text.split():
            for term in common.extract_terms(word):
                counts[term] = counts.get(term, 0) + 1
                first.setdefault(term, len(first))
    ordered = sorted(counts, key=lambda term: (-counts[term], first[term]))
    return [term for term in ordered if not term.startswith("#")][:TAG_LIMIT]

if __name__ == "__main__":
    common.require_python()
    raise SystemExit(main())
