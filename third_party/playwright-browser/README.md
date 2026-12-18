# third_party/playwright-browser

Pinned Chrome for Testing `chromium-headless-shell` (revision 1255) and the
Debian bookworm arm64 shared-library/font closure used by the standalone
Playwright server image (`//core:playwright_image`).

| File | Purpose |
| --- | --- |
| `pin.json` | Single source of truth for the browser archive and every Debian package: URLs, SHA-256, versions, destinations. |
| `playwright-browser-module-extension.bzl` | Downloads/verifies the browser archive and packages, checks the extracted binary digest, unpacks `.deb` files, and generates the external `BUILD.bazel`. |
| `BUILD.bazel` | Exports provenance files and the installation marker. |
| `LICENSE`, `NOTICE`, `THIRD_PARTY_NOTICES` | Provenance and license inventory. |
| `INSTALLATION_COMPLETE` | Empty marker placed next to the Playwright browser directory in the image. |

`MODULE.bazel` wires the extension and `use_repo(..., "playwright_browser")`.
The external repository exposes `@playwright_browser//:browser`,
`@playwright_browser//:browser_executables`, and
`@playwright_browser//:libraries`.

The browser archive is the official Chrome for Testing arm64 headless shell
(`storage.googleapis.com/chrome-for-testing-public`) cut for Playwright 1.65.1
revision 1255; `pin.json` records both the archive and extracted-binary
SHA-256. The Debian packages are the complete library closure of the headless
shell plus the compact DejaVu core font set (no full host font tree, no
glibc/libstdc++ duplication: those come from `//third_party/glibc-userland`).

## Playwright server image contract

`bazel build //core:playwright_image_tar_file` produces the OCI tarball
tagged `harness/playwright:latest` (the same tarball is available via
`//core:playwright_tarball` and is archived as `playwright-container.tar` in the
OpenCode deployment archive).

- Entrypoint: `/bin/bun /opt/playwright/node_modules/playwright/cli.js
  run-server --host 127.0.0.1 --path /`. The port is not baked into the image.
  `ctr run` positional arguments after the image/container replace the image
  entrypoint, so name the full server command and append `--port`, for example:
  `ctr run --rm --net-host harness/playwright:latest playwright /bin/bun
  /opt/playwright/node_modules/playwright/cli.js run-server --host 127.0.0.1
  --port 8931 --path /`. The server then prints
  `Listening on ws://127.0.0.1:<port>/` and serves the `Running` HTTP status at
  `http://127.0.0.1:<port>/`.
- Stable paths: Playwright 1.65.1 at `/opt/playwright/node_modules/playwright`
  and `playwright-core`; Chrome for Testing `chromium-headless-shell` revision
  1255 at `/opt/playwright/browsers/chromium_headless_shell-1255` with marker
  `INSTALLATION_COMPLETE`; the Bun wrapper at `/bin/bun` (implemented by the
  OpenCode binary at `/bin/opencode`, no Node anywhere in the image).
- Environment: `PLAYWRIGHT_BROWSERS_PATH=/opt/playwright/browsers`,
  `HOME=/root`, and `XDG_{CACHE,CONFIG,DATA,STATE}_HOME` mapped to `/cache`,
  `/config`, `/data`, and `/state`.
- Self-contained: glibc userland, the pinned Debian bookworm arm64 library and
  DejaVu font closure, and CA certificates are baked in. Nothing is downloaded
  at runtime and no host browser cache or Node installation is consulted.
- `bazel test //core:playwright_image_test` composes the image layers,
  verifies the declared config/env, and launches the headless shell under
  bubblewrap for a real page-content check plus the `run-server` HTTP probe.
