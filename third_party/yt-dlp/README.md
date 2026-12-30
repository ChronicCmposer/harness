# yt-dlp

This package pins the core `yt-dlp` Python package from the PyPI source
distribution (Unlicense), as recorded in `pin.json`.
It does not vendor the archive bytes; Bazel fetches the sdist at build time
from the pinned URL and verifies it against the pinned SHA-256.

The module extension extracts the sdist using the versioned `strip_prefix` recorded in `pin.json`,
prunes every top-level entry except the core `yt_dlp` package directory, and
generates the external repository's `BUILD.bazel` from code. The upstream
`dependencies` list is empty and no optional extras are installed.

## Targets

- `//third_party/yt-dlp:yt_dlp_runtime_tar` packages the core `yt_dlp` tree at
  `/usr/lib/python3.15/site-packages/yt_dlp` (the pinned Python site-packages
  path) and the launcher at
  `/usr/bin/yt-dlp` (a Python script with `#!/usr/bin/python3`). It is composed
  into `//core:opencode_rootfs` and therefore into `//core:opencode_image`.
- `@yt_dlp//:yt_dlp` is the generated filegroup over the pruned package tree.

The launcher calls `yt_dlp.main` from the interpreter at `/usr/bin/python3`.
yt-dlp discovers the JavaScript runtime `bun` from `PATH` (`/bin/bun` comes
from the OpenCode image wrapper); no Node binary is packaged or required.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `asset`, `sha256`, and
`strip_prefix` together. `asset` must be the basename of `upstream`, and
`strip_prefix` is the sdist's top-level `yt_dlp-<version>` directory. Verify
the artifact hash before committing:

```sh
curl -fsSL '<upstream>' | sha256sum
```

That value must equal `sha256`.

## License and provenance

yt-dlp is released into the public domain under the Unlicense. `LICENSE` is
the verbatim upstream license text from the pinned sdist. `NOTICE` records the
pinned artifact provenance, and `THIRD_PARTY_LICENSES/Unlicense.txt` in the
image carries the same text for the shipped runtime.
