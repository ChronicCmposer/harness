"""Asserts the Bazel Python toolchain matches the pinned CPython version."""

import gzip  # noqa: F401  # stdlib import must succeed
import json
import sys
import tarfile  # noqa: F401  # stdlib import must succeed
import zlib  # noqa: F401  # stdlib import must succeed


def main():
    with open(sys.argv[1], encoding="utf-8") as handle:
        pinned = json.load(handle)["version"].split("+", 1)[0]
    expected = tuple(int(part) for part in pinned.split("."))
    assert sys.version_info[:3] == expected, (sys.version_info[:3], expected)
    print("Python %d.%d.%d" % sys.version_info[:3])


if __name__ == "__main__":
    main()
