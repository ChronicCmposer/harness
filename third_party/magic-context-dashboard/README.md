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
