# magic-context-dashboard

Pinned Magic Context dashboard source archive for the serve-only dashboard build.

- Upstream: `https://github.com/cortexkit/magic-context`
- Commit: `599f095d31bf8d38c479057794337db349852652` (workspace version 0.21.8)
- Archive: `magic-context-599f095d31bf8d38c479057794337db349852652.tar.gz`
- sha256: `6269847319c8ea40ad9f7653c3351b6c098996083992db5d2e299da396238684`
- License: MIT (see `LICENSE`)

`magic-context-dashboard-module-extension.bzl` fetches the commit archive, verifies
the sha256 from `pin.json`, strips the top-level directory, and exposes the
untouched source tree as `@magic_context_dashboard//:tree` (`//third_party/magic-context-dashboard:tree`).
No upstream desktop/Tauri build runs at fetch time.

The Rust dependency closure of the serve-only dashboard is pinned separately as
per-crate `third_party/<crate>` packages; the source archive stays verbatim for
the frontend pipeline and the serve-only Rust crate overlay.

## Frontend pipeline

The dashboard SPA is built dashboard-locally, without coupling to
`third_party/opencode/source_build`, from pinned source and pinned npm tarballs.

- `npm.lock.json` is generated from the pinned archive's `bun.lock` and
  `packages/dashboard/package.json` (source hashes recorded in the manifest).
  It lists 194 target-compatible (`linux`/`arm64`/`glibc`) npm packages with
  fixed `https://registry.npmjs.org/...` tarball URLs, locked `sha512-...` SRI
  integrity, normalized extraction destinations, platform filters, and a
  `never_run` install-script policy (no package install script runs). The
  nested `pi-ai-086` package lands under `packages/pi-plugin/node_modules/`.
- `magic-context-dashboard-npm.bzl` validates the manifest at repository
  evaluation time and downloads every tarball with Bazel
  `ctx.download(..., integrity = ...)` into `@magic_context_dashboard_npm`.
- `dashboard_frontend.go` is the Go exec-platform tool (`:frontend_tool`). Its
  `deps` subcommand regenerates or validates `npm.lock.json` without network
  access; its `build` subcommand stages the frontend source files (including
  `bun.lock`), verifies the staged `packages/dashboard/package.json` and
  `bun.lock` SHA-256 hashes against the manifest source hashes, verifies
  each tarball's SRI, extracts pinned tarballs offline into a scratch
  `node_modules` tree, runs `generate-config-manifests.ts` and
  `vite build --outDir` with the pinned Bun toolchain in a sanitized
  environment (`PATH=/nonexistent`, scratch `HOME`/`TMPDIR`/Bun cache, proxies
  blackholed, telemetry disabled), validates the generated `dist/` tree, and
  writes the Rust asset module.
- `frontend_build.bzl` provides the `frontend_build` action and
  `frontend_output` selector. `generate:config` and Vite run without a package
  manager or network; no shell script is involved.

Regenerate the committed lockfile from the pinned source directory or tag
archive (authoring only; not run at build time):

```sh
bazel run //third_party/magic-context-dashboard:frontend_tool -- \
  deps --source /path/to/magic-context \
  --out "$PWD/third_party/magic-context-dashboard/npm.lock.json"
bazel run //third_party/magic-context-dashboard:frontend_tool -- \
  deps --validate "$PWD/third_party/magic-context-dashboard/npm.lock.json"
```

## Public Bazel targets and asset interface

- `//third_party/magic-context-dashboard:frontend_build` builds the SPA and
  asset module in one action.
- `//third_party/magic-context-dashboard:frontend_dist` is the Vite `dist/`
  tree artifact (`index.html`, `assets/index-*.js`, `assets/index-*.css`,
  `assets/theme-boot.js`). Vite config keeps the default root-absolute base
  `/`, so HTML asset references stay `/assets/...`.
- `//third_party/magic-context-dashboard:frontend_assets_rs` is the generated
  Rust module. It exposes:

  ```rust
  pub struct Asset {
      pub data: &'static [u8],
      pub content_type: &'static str,
  }
  pub fn get(path: &str) -> Option<Asset>
  ```

  Paths are relative to `dist/` (for example `index.html`,
  `assets/index-*.js`) and every asset is embedded with
  `include_bytes!("frontend.dist/<path>")`. Content types match the Rust
  server's `mime_for_path` mapping. Consumers include the generated file
  (for example `include!(env!("DASHBOARD_FRONTEND_ASSETS_RS"))`) and list both
  `:frontend_assets_rs` and `:frontend_dist` in `compile_data` so the relative
  `include_bytes!` paths resolve.

Tests: `bazel test //third_party/magic-context-dashboard:frontend_tool_test
//third_party/magic-context-dashboard:frontend_assets_test`.

## Serve-only Rust build

The dashboard binary is built as a static target-platform `rust_binary` from
the pinned source archive plus a serve-only overlay in an external repository
(`@magic_context_dashboard_serve`, tag `magic_context_dashboard.serve`, defined
by `magic-context-dashboard-serve.bzl`):

- `overlay/main.rs` replaces the Tauri entrypoint. It accepts only the
  serve-only CLI: `--serve` is required (missing prints a usage line on stderr
  and exits 2), with `--host`, an optional positional `<port>` after `--serve`,
  `--allow-remote`, `--help`, and `--version`.
- `patches/commands.patch` and `patches/config.patch` remove Tauri command
  attributes and map `tauri::State` to a plain shared reference while leaving
  the command logic unchanged.
- `patches/serve_mod.patch` replaces `rust-embed`/`Assets` with the generated
  Phase 4 asset module (`DASHBOARD_FRONTEND_ASSETS_RS`), removes the browser
  launch/`open` path and `has_gui_display`, and exposes `token_file` for tests.
  Serve defaults (`127.0.0.1:9077`), remote-bind acknowledgment, Host/Origin
  checks, request limits, and security headers are unchanged.
- `sqlite3_native` compiles the pinned `libsqlite3-sys` `sqlite3/sqlite3.c`
  with the hermetic C toolchain and the upstream bundled flags, including
  `-DSQLITE_DEFAULT_MEMSTATUS=0`, and is attached through `link_deps` with the
  statically built `//third_party/openssl:openssl` for `reqwest` native TLS.
- `dashboard_lib` compiles the serve-only dashboard modules (generated asset
  module in `compile_data`) and `dashboard` links it into the static
  aarch64 musl binary. `dashboard_test` covers stable-token handling, CLI
  behavior, embedded SPA/content-type serving, and a fixture SQLite dispatch
  smoke test.

Targets: `//third_party/magic-context-dashboard:dashboard` (binary) and
`//third_party/magic-context-dashboard:dashboard_test`.

## Deployment wiring

`//core:dashboard_image` packages the serve-only binary into a linux/arm64
scratch OCI image tagged `harness/dashboard:latest`; its tarball
(`//core:dashboard_image_tar_file`, archived as `dashboard-container.tar`) is
imported by the `images` deploy check. `systemd/harness-dashboard.service` runs
it with `ctr run --rm --net-host` on `127.0.0.1:9077`, bind-mounts the shared
OpenCode host trees (`/var/lib/opencode/{data,config,dev,state}`), loads the
encrypted `opencode-password` credential read-only at `/run/opencode-password`,
and sets `MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log`. The `dashboard`
deploy check idempotently provisions the stable token at
`/var/lib/opencode/data/dashboard-token` (in-container `/data/dashboard-token`).
The server is reached through the reverse proxy's `routes` host-to-upstream
table (`"<dashboard-host>": "http://127.0.0.1:9077"`), with the hostname in DNS
and in the proxy TLS certificate SAN; open the SPA as
`https://<dashboard-host>/#token=<token>`. See `deploy/README.md` and
`docs/opencode-config-migration.md` for the full runtime and operator contract.
