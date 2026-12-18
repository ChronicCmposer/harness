#!/usr/bin/env python3
"""Multi-round helpers for the video-search skill (``SKILL.md`` §3.2).

The pipeline scripts never read ``plan.json``. These helpers validate the
agent-maintained plan and assemble the two final input files: the union job
(``final-job.json``) and the concatenated source summaries
(``all-sources.json``). They perform no network or discovery work.
"""
import argparse
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import common  # noqa: E402


def _load(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def _write_atomic(path, payload):
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, ensure_ascii=False, indent=2)
        handle.write("\n")
    os.replace(tmp, path)


def build_final_job(plan):
    """Dedupe all round queries case-insensitively, preserving round order."""
    queries, seen = [], set()
    for entry in plan.get("rounds", []):
        if entry.get("dead"):
            continue
        for query in entry.get("queries", []):
            key = query.strip().lower()
            if key and key not in seen:
                seen.add(key)
                queries.append(query.strip())
    if len(queries) < 3:
        raise ValueError("final-job: fewer than 3 distinct round queries")
    return {"topic": plan["topic"], "queries": queries,
            "window": plan["window"], "max_per_query": plan["max_per_query"]}


def build_sources(run):
    """Concatenate every round's source summaries in round order."""
    summaries = []
    for name in sorted(os.listdir(run)):
        path = os.path.join(run, name, "sources.json")
        if name.startswith("round-") and os.path.isfile(path):
            items = _load(path)
            if not isinstance(items, list):
                raise ValueError(f"{path}: must be a JSON array")
            for index, item in enumerate(items):
                problems = common.validate_source_summary(item)
                if problems:
                    raise ValueError(f"{path}: item {index}: {problems[0]}")
            summaries.extend(items)
    return summaries


def _shell_quote(value):
    """Return a single-quoted shell word that is safe to `eval`."""
    return "'" + str(value).replace("'", "'\\''") + "'"


def shell_vars(run):
    """Print shell assignments for the final verify/rank commands."""
    plan = _load(os.path.join(run, "plan.json"))
    problems = common.validate_plan(plan)
    if problems:
        raise ValueError("; ".join(problems))
    job = _load(os.path.join(run, "final-job.json"))
    window = job.get("window")
    if not isinstance(window, dict) or not isinstance(window.get("after"), str) or not isinstance(window.get("before"), str):
        raise ValueError("final-job.window must contain string after/before values; re-run prepare")
    return "\n".join([
        f"AFTER={_shell_quote(window['after'])}",
        f"BEFORE={_shell_quote(window['before'])}",
        f"TARGET={_shell_quote(plan['target'])}",
        f"FETCHER={_shell_quote(plan.get('fetcher', 'auto'))}",
    ])


def prepare(run):
    plan = _load(os.path.join(run, "plan.json"))
    problems = common.validate_plan(plan)
    if problems:
        raise ValueError("; ".join(problems))
    _write_atomic(os.path.join(run, "final-job.json"), build_final_job(plan))
    _write_atomic(os.path.join(run, "all-sources.json"), build_sources(run))


def build_parser():
    parser = argparse.ArgumentParser(
        prog="rounds.py", description="multi-round plan/final-input helpers")
    sub = parser.add_subparsers(dest="command", required=True)
    prepare_parser = sub.add_parser(
        "prepare", help="validate plan.json; write final-job.json + all-sources.json")
    prepare_parser.add_argument("--run", required=True, help="run directory")
    validate_parser = sub.add_parser("validate-plan", help="validate plan.json")
    validate_parser.add_argument("path", help="plan.json path")
    vars_parser = sub.add_parser("vars", help="print final-command shell variables")
    vars_parser.add_argument("--run", required=True, help="run directory")
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        if args.command == "validate-plan":
            problems = common.validate_plan(_load(args.path))
            for problem in problems:
                print(f"plan: {problem}", file=sys.stderr)
            return common.EXIT_USAGE if problems else common.EXIT_OK
        if args.command == "vars":
            print(shell_vars(args.run))
            return common.EXIT_OK
        prepare(args.run)
    except (OSError, ValueError, KeyError, TypeError) as error:
        print(f"video-search: rounds: {error}", file=sys.stderr)
        return common.EXIT_USAGE
    return common.EXIT_OK


if __name__ == "__main__":
    raise SystemExit(main())
