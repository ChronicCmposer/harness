"""Count DeepSeek tokens across a newline-delimited list of absolute file paths.

Reads absolute paths from stdin, tokenizes every listed file, and reports one
aggregate JSON object on stdout. stderr is reserved for errors.
"""

import json
import os
import sys
import time
from typing import Any, NoReturn


def _fail(message: str) -> NoReturn:
    print(f"count_tokens_in_files: {message}", file=sys.stderr)
    raise SystemExit(1)


def _load_tokenizer() -> Any:
    try:
        from deepseek_tokenizer import ds_token
    except Exception as error:
        _fail(f"could not load tokenizer: {error}")
    return ds_token


def _read_stdin_utf8() -> str:
    raw = sys.stdin.buffer.read()
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError as error:
        _fail(f"stdin is not valid UTF-8: {error}")


def _parse_paths(text: str) -> list[str]:
    paths = []
    for line in text.split("\n"):
        if line.endswith("\r"):
            line = line[:-1]
        if not line.strip():
            continue
        paths.append(line)
    return paths


def _read_file_utf8(path: str) -> tuple[str, int]:
    if not os.path.isabs(path):
        _fail(f"path is not absolute: {path}")
    if not os.path.exists(path):
        _fail(f"path is not a readable regular file: {path} (does not exist)")
    if not os.path.isfile(path):
        _fail(f"path is not a readable regular file: {path} (not a regular file)")
    if not os.access(path, os.R_OK):
        _fail(f"path is not a readable regular file: {path} (not readable)")

    raw = open(path, "rb").read()
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        _fail(f"{path} is not valid UTF-8: {error}")
    return text, len(raw)


def _wc_stats(text: str, byte_count: int) -> dict[str, int]:
    return {
        # Newline count, matching `wc -l`.
        "lines": text.count("\n"),
        "words": len(text.split()),
        "chars": len(text),
        "bytes": byte_count,
    }


def _write_report(report: dict[str, Any]) -> int:
    try:
        json.dump(report, sys.stdout)
        sys.stdout.write("\n")
        sys.stdout.flush()
    except BrokenPipeError:
        # The reader closed the pipe. Redirect stdout to /dev/null so the
        # interpreter's exit-time flush cannot raise again.
        devnull = os.open(os.devnull, os.O_WRONLY)
        os.dup2(devnull, sys.stdout.fileno())
        os.close(devnull)
        return 1
    return 0


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")

    started_at = time.perf_counter()
    ds_token = _load_tokenizer()
    tokenizer_loaded_at = time.perf_counter()

    stdin_text = _read_stdin_utf8()
    stdin_read_at = time.perf_counter()

    paths = _parse_paths(stdin_text)
    texts: list[str] = []
    totals = {"lines": 0, "words": 0, "chars": 0, "bytes": 0}
    for path in paths:
        text, byte_count = _read_file_utf8(path)
        texts.append(text)
        file_wc = _wc_stats(text, byte_count)
        for key in totals:
            totals[key] += file_wc[key]
    files_read_at = time.perf_counter()

    token_count = 0
    for text in texts:
        try:
            token_count += len(ds_token.encode(text))
        except Exception as error:
            _fail(f"tokenization failed: {error}")
    tokenized_at = time.perf_counter()

    load = round(tokenizer_loaded_at - started_at, 6)
    stdin_read = round(stdin_read_at - tokenizer_loaded_at, 6)
    read_files = round(files_read_at - stdin_read_at, 6)
    tokenize = round(tokenized_at - files_read_at, 6)

    report = {
        "token_count": token_count,
        "file_count": len(paths),
        "wc": totals,
        "timing_seconds": {
            "tokenizer_load": load,
            "stdin_read": stdin_read,
            "read_files": read_files,
            "tokenize": tokenize,
            # Total is the sum of the reported components so they reconcile.
            "total": round(load + stdin_read + read_files + tokenize, 6),
        },
    }
    return _write_report(report)


if __name__ == "__main__":
    raise SystemExit(main())
