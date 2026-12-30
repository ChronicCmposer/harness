# third_party/playwright

Pinned npm tarballs for the shared Playwright client library used by the
migrated browser skills (`video-search`, `dnn-latest`,
`engineering-blog-trends`) under `/config/opencode/skills/node_modules`.

## Contents

| File | Purpose |
| --- | --- |
| `pin.json` | Single source of truth for `playwright` and `playwright-core`: versions, URLs, SHA-256, destinations, entry points. |
| `playwright-module-extension.bzl` | Module extension that downloads/verifies both tarballs, extracts them under `node_modules/`, validates the pinned entry points, and generates the external `BUILD.bazel`. |
| `BUILD.bazel` | Exports provenance files and packages the extracted tree as `//third_party/playwright:node_modules`. |
| `LICENSE`, `NOTICE` | Apache-2.0 license and upstream notice from the Playwright package. |
| `THIRD_PARTY_NOTICES` | Package and license inventory; versions, URLs, and SHA-256 are in `pin.json`. |

## Consumption

`MODULE.bazel` wires the extension:

```starlark
playwright = use_extension("//third_party/playwright:playwright-module-extension.bzl", "playwright")
playwright.archive(name = "playwright")
use_repo(playwright, "playwright")
```

The external repository `@playwright` exposes `@playwright//:sources` (the
`node_modules/playwright` and `node_modules/playwright-core` trees).
`//third_party/playwright:node_modules` is a `pkg_tar` whose entries are
`node_modules/playwright/...` and `node_modules/playwright-core/...`; the
`skills/BUILD.bazel` packaging target places it at
`config/opencode/skills/node_modules/`.

No npm/bun install and no runtime download occurs. Browser binaries are not
part of the package; browser scripts connect to `PLAYWRIGHT_WS_ENDPOINT` in the
deployment (or launch a local Chromium only when the variable is absent).

## Updating the pin

1. Fetch the new upstream tarballs from `https://registry.npmjs.org/<name>/-/<name>-<version>.tgz`
   and compute their lowercase SHA-256 digests.
2. Update `version`, `upstream`, `asset`, `sha256`, `base_dest`, and
   `entry_point` for `playwright`, and the matching entry in `files` for
   `playwright-core` (both must be the same version: `playwright` depends on an
   exact `playwright-core`).
3. Replace `LICENSE`/`NOTICE` if upstream changed them and update
   `THIRD_PARTY_NOTICES`.
4. Run `bazel test //third_party:verify_playwright` and
   `bazel build //third_party/playwright:node_modules`.
