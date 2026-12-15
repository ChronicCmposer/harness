"""Count DeepSeek tokens in UTF-8 text read from stdin until EOF.

Reports a single JSON object on stdout. stderr is reserved for errors.
"""

import json
import os
import sys
import time
from typing import Any, NoReturn


def _fail(message: str) -> NoReturn:
    print(f"count_tokens: {message}", file=sys.stderr)
    raise SystemExit(1)


def _load_tokenizer() -> Any:
    try:
        from deepseek_tokenizer import ds_token
    except Exception as error:
        _fail(f"could not load tokenizer: {error}")
    return ds_token


def _encode(ds_token: Any, text: str) -> list[int]:
    try:
        return ds_token.encode(text)
    except Exception as error:
        _fail(f"tokenization failed: {error}")


def _read_stdin_utf8() -> tuple[str, int]:
    raw = sys.stdin.buffer.read()
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        _fail(f"stdin is not valid UTF-8: {error}")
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

    text, byte_count = _read_stdin_utf8()
    stdin_read_at = time.perf_counter()

    token_ids = _encode(ds_token, text)
    tokenized_at = time.perf_counter()

    load = round(tokenizer_loaded_at - started_at, 6)
    read = round(stdin_read_at - tokenizer_loaded_at, 6)
    tok = round(tokenized_at - stdin_read_at, 6)

    report = {
        "token_count": len(token_ids),
        "wc": _wc_stats(text, byte_count),
        "timing_seconds": {
            "tokenizer_load": load,
            "stdin_read": read,
            "tokenize": tok,
            # Total is the sum of the reported components so they reconcile.
            "total": round(load + read + tok, 6),
        },
    }
    return _write_report(report)


if __name__ == "__main__":
    raise SystemExit(main())
