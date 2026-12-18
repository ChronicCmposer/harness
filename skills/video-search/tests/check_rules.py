"""Mechanical rule gate (design §8.3).

AST-scans scripts/*.py and tests/*.py for the stdlib allowlist, bare/silent
exception handlers, and network imports in tests; verifies fixture checksums
against tests/fixtures/MANIFEST.md; checks the exact Playwright pin; and prints
a warn-only line-budget report. Exit 1 on any violation.
"""
import ast
import hashlib
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPTS = os.path.join(ROOT, "scripts")
TESTS = os.path.join(ROOT, "tests")
FIXTURES = os.path.join(TESTS, "fixtures")

ALLOWLIST = {
    "argparse", "concurrent.futures", "datetime", "fcntl", "heapq", "json", "math",
    "os", "pathlib", "random", "re", "sqlite3", "subprocess", "sys", "tempfile",
    "time", "typing", "urllib.parse", "urllib.request", "urllib.error",
    "xml.etree.ElementTree", "unittest", "hashlib", "ast", "io", "contextlib",
    "dataclasses", "email.utils", "threading", "common", "dataapi", "dataapi_auth",
}
BUDGETS = {
    "scripts/common.py": 300, "scripts/browse.mjs": 200,
    "scripts/snippets/yt_results.js": 80, "scripts/yt_find.py": 300,
    "scripts/yt_verify.py": 350, "scripts/yt_rank.py": 300,
    "scripts/channels_merge.py": 100,
    "scripts/dataapi.py": 400, "scripts/dataapi_auth.py": 250,
}
NETWORK = ("socket", "http", "urllib.request")


def _imported_modules(tree):
    modules = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            modules.extend(alias.name for alias in node.names)
        elif isinstance(node, ast.ImportFrom):
            base = "." * node.level + (node.module or "")
            modules.append(base)
            if node.module in ("urllib", "http", "socket"):
                modules.extend(f"{node.module}.{alias.name}" for alias in node.names)
    return modules


def _is_allowed(module):
    return module in ALLOWLIST or any(
        module.startswith(prefix + ".") for prefix in ALLOWLIST)


def _is_network(module):
    return any(module == name or module.startswith(name + ".") or
               (name == "http" and module.startswith("http.")) for name in NETWORK)


def _is_silent(handler):
    return all(isinstance(stmt, (ast.Pass, ast.Continue)) or
               (isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Constant) and
                stmt.value.value is Ellipsis) for stmt in handler.body)


def _exception_violations(path, tree):
    problems = []
    for node in ast.walk(tree):
        if not isinstance(node, ast.ExceptHandler):
            continue
        where = f"{path}:{node.lineno}"
        if node.type is None:
            problems.append(f"{where}: bare except")
            continue
        name = node.type.id if isinstance(node.type, ast.Name) else None
        if name in ("Exception", "BaseException") and _is_silent(node):
            problems.append(f"{where}: except {name} silently passes/continues")
    return problems


def _scan_source(path, is_test):
    label = os.path.relpath(path, ROOT)
    with open(path, encoding="utf-8") as handle:
        source = handle.read()
    try:
        tree = ast.parse(source, filename=path)
    except SyntaxError as error:
        return [f"{label}: syntax error: {error}"]
    problems = []
    for module in _imported_modules(tree):
        if not module or module.startswith("."):
            continue
        if not _is_allowed(module):
            problems.append(f"{label}: import not allowed: {module}")
        if is_test and os.path.basename(path) != "test_live.py" and _is_network(module):
            problems.append(f"{label}: network import in test: {module}")
    problems.extend(_exception_violations(label, tree))
    return problems


def _python_files(directory):
    return sorted(os.path.join(directory, name) for name in os.listdir(directory)
                  if name.endswith(".py") and os.path.isfile(os.path.join(directory, name)))


def _sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _manifest_rows(path):
    rows = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            if not line.strip().startswith("|"):
                continue
            cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
            if len(cells) < 4 or cells[0] in ("path", "---") or set(cells[0]) == {"-"}:
                continue
            rows.append(cells)
    return rows


def _fixture_problems():
    manifest = os.path.join(FIXTURES, "MANIFEST.md")
    if not os.path.isfile(manifest):
        return [f"tests/fixtures/MANIFEST.md: missing"]
    rows = _manifest_rows(manifest)
    problems = []
    listed = set()
    for cells in rows:
        rel, sha = cells[0], cells[-1]
        listed.add(rel)
        path = os.path.join(FIXTURES, rel)
        if not os.path.isfile(path):
            problems.append(f"fixtures/{rel}: listed in MANIFEST but missing")
        elif _sha256(path) != sha:
            problems.append(f"fixtures/{rel}: sha256 mismatch")
    actual = {os.path.relpath(os.path.join(dirpath, name), FIXTURES)
              for dirpath, _, names in os.walk(FIXTURES) for name in names}
    for missing in sorted(actual - listed - {"MANIFEST.md"}):
        problems.append(f"fixtures/{missing}: missing from MANIFEST")
    return problems


def _package_problems():
    path = os.path.join(SCRIPTS, "package.json")
    if not os.path.isfile(path):
        return ["scripts/package.json: missing"]
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    pin = data.get("dependencies", {}).get("playwright")
    return [] if pin == "1.65.1" else [
        f"scripts/package.json: playwright must be pinned exactly to 1.65.1 (got {pin!r})"]


def _budget_report():
    for rel, budget in BUDGETS.items():
        path = os.path.join(ROOT, rel)
        if not os.path.isfile(path):
            continue
        with open(path, encoding="utf-8") as handle:
            lines = sum(1 for _ in handle)
        if lines > budget * 1.3:
            print(f"BUDGET warn: {rel}: {lines} lines > {budget} (+30%)")


def main():
    problems = []
    for path in _python_files(SCRIPTS):
        problems.extend(_scan_source(path, is_test=False))
    for path in _python_files(TESTS):
        problems.extend(_scan_source(path, is_test=True))
    problems.extend(_fixture_problems())
    problems.extend(_package_problems())
    _budget_report()
    for problem in problems:
        print(problem)
    return 1 if problems else 0


if __name__ == "__main__":
    raise SystemExit(main())
