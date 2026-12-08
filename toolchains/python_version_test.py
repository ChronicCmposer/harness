"""Asserts the selected Bazel Python toolchain is the pinned CPython 3.15.2."""

import gzip  # noqa: F401  # stdlib import must succeed
import sys
import tarfile  # noqa: F401  # stdlib import must succeed
import zlib  # noqa: F401  # stdlib import must succeed


def main():
    assert sys.version_info[:3] == (3, 15, 2), sys.version_info[:3]
    print("Python %d.%d.%d" % sys.version_info[:3])


if __name__ == "__main__":
    main()
