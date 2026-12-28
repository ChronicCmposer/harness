---
status: in-progress
phase: 4
updated: 2026-12-27
---

# Implementation Plan — Magic Context dashboard serve deployment

## Goal
Build and deploy the Magic Context dashboard as a hermetic serve-only container behind the existing opencode-proxy tunnel, with a pinned Rust/Go build pipeline, a local OpenCode REST shim, shared credentials, relocated logs, and stable token provisioning.

Each phase fits in one context window and ends with implementation verification, review, defect classification, and defect-log update. Before editing, each phase loads its listed skills and follows the repository's no-comments, ownership/mode, and no-unrequested-commit rules. An open Critical or Major defect blocks the next phase. Do not commit, tag, push, publish, deploy, or restart live services unless the user explicitly asks.

## Context & Decisions
| Decision | Rationale | Source |
|----------|-----------|--------|
| Build the dashboard serve-only from the pinned source archive commit `599f095d31bf8d38c479057794337db349852652` (sha256 `6269847319c8ea40ad9f7653c3351b6c098996083992db5d2e299da396238684`) | The published Tauri binary carries GTK/WebKitGTK dependencies that cannot run in the harness rootfs; only the `--serve` web service is deployed | `third_party/README.md`, `packages/dashboard/src-tauri/Cargo.toml`, earlier design rounds |
| Provide the Rust dependency closure as manual per-crate third-party packages (pin.json + module extension + static `_render_build_file`), generated locally but generator not committed | Matches Harness's existing crate-package contract and avoids rules_rs `crate.from_cargo`, whose 0.2.5 annotations cannot override crate build targets | `third_party/README.md`, `third_party/serde_json/`, earlier design rounds |
| Keep one shared pin per shared Rust crate; use the newer semver-compatible version and bump older Harness pins | Avoids maintaining duplicate pins across Harness and the dashboard | Earlier design rounds |
| Build bundled SQLite with a Bazel `cc_library` compiling `libsqlite3-sys`'s `sqlite3/sqlite3.c` (including `-DSQLITE_DEFAULT_MEMSTATUS=0`) and overlay `libsqlite3-sys` to include its shipped bundled bindings | Manual per-crate pins do not run `build.rs`; preserves upstream SQLite configuration | `packages/dashboard/src-tauri/.cargo/config.toml`, earlier design rounds |
| Replace Tauri/rust-embed with a serve-only overlay: required `--serve`, no browser launch/`open` crate, minimal axum features, generated `include_bytes!` asset module | Removes desktop/Tauri dependencies and crate-relative `../dist` resolution | `serve/mod.rs`, earlier design rounds |
| Build the SPA with a dashboard-local frontend pipeline: pinned npm.lock.json with fixed URLs+SRI, Go node_modules assembler, Go builder using `//third_party/bun` in a sanitized env running `generate:config` + `vite build` | Reuses the preserved source-build pattern without coupling to the OpenCode workspace build | `third_party/opencode/source_build/`, earlier design rounds |
| Use Bun 1.4.4 for the first build, then bump `//third_party/bun` to 1.4.5 and verify `bazel build //...` | Dashboard declares `bun >=1.4.0`; Harness already pins 1.4.4 and upstream CI pins 1.4.5 | `third_party/bun/`, earlier design rounds |
| Deploy a separate minimal dashboard container as `//core:dashboard_image`, `systemd/harness-dashboard.service`, and matching deploy/import/check wiring | Isolates the web service from the OpenCode container while sharing host bind mounts and network namespace | Earlier design rounds |
| Set `MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log` in both containers and mount `/var/lib/opencode/state` at `/state/` in the dashboard | Plugin and dashboard both honor `MAGIC_CONTEXT_LOG_PATH`; keeps logs in persistent non-portable state outside `/data` | `getMagicContextLogPath`, `log_parser`, earlier design rounds |
| Provision a stable dashboard token at `/var/lib/opencode/data/dashboard-token` (mode `0600`, root-owned, random 32+ URL-safe chars, never overwrite a valid existing file) in deploy | The dashboard reads a stable `dashboard-token` file when present and does not print/open a random-token URL; deploy owns idempotent provisioning | `serve/token_file.rs`, earlier design rounds |
| Add a generic `routes: {host: upstream}` map to opencode-proxy local config, with `--opencode-url` fallback, Host rewrite, and same-origin Origin rewrite | Serves the dashboard through the existing mTLS tunnel without path rewriting or a dashboard-specific hardcoded pair | `/root/dev/opencode-proxy/config.go`, `/root/dev/opencode-proxy/local.go`, earlier design rounds |
| Package an OpenCode REST shim as single-file static Rust `third_party/opencode/opencode-cli-shim.rs`, target `//third_party/opencode:opencode_cli_shim`, installed at `/bin/opencode-cli-shim` with symlink `/bin/opencode` in the dashboard image only | The dashboard needs only `--version`, `models [--verbose]`, and `api model.list`; target-platform tools are Rust, exec-platform build tools are Go, and no shell scripts are allowed in the deployment | Earlier design rounds; user policy |
| Shim authenticates with HTTP Basic `opencode:<password>` from `OPENCODE_PASSWORD_FILE` loaded from the existing encrypted `opencode-password` systemd credential; server URL from `OPENCODE_SERVER_URL` defaulting to `http://127.0.0.1:4096` | Matches OpenCode v2 server auth and keeps no plaintext password in env or image; allows tests/port overrides | OpenCode server auth docs, earlier design rounds |
| Keep dashboard `SHELL` unset in the image/service so probes use the dashboard process environment | The dashboard falls back to `ProbeEnvironment::DashboardProcess` when no login shell exists; the minimal image has no `/bin/sh` | `commands.rs` `model_probe_environment`, earlier design rounds |

## Phase 1: opencode-proxy generic host routes [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: nothing.

- [x] 1.1 Inspect `opencode-proxy` config/main/local code, tests, README, and example config; confirm the local reverse proxy construction and test seams before editing.
- [x] 1.2 Add the local-only `routes` JSON object map to `config.go` with strict host/upstream validation and JSON round-trip/default behavior; update `config.example.json` and README.
- [x] 1.3 Build the local router in `local.go` (plus `main.go` wiring): route by lowercased Host, rewrite Host to target, rewrite same-origin Origin to target scheme/host, leave cross-origin/malformed Origin untouched, fall back to `--opencode-url`.
- [x] 1.4 Add deterministic unit/integration tests in `opencode-proxy` covering route selection, fallback, Host rewrite, Origin rewrite/skip, validation failures, and existing behavior.
- [x] 1.5 Run `gofmt`, `go test ./...`, review with `code-review`, log defects in both defect logs, and update this plan with exact verification evidence.

Phase 1 verification evidence (2026-12-27):
- `gofmt -l config.go config_test.go local.go local_test.go main.go integration_test.go` → no output.
- `go vet ./...` → no output.
- `go test ./...` → `ok github.com/ChronicCmposer/opencode-proxy 1.370s`.
- `go test -run 'TestLoadConfigRoutes|TestLoadConfigRejectsInvalidRoutes|TestLocalReverseProxy' -v` → all route/config tests PASS.
- Go toolchain resolved from the Bazel cache (`.../bin/go`, go1.27.4 linux/arm64) because `go` is not on PATH in this sandbox.
- Review: `code-review` loaded; full Phase 1 diff inspected; No defects found (see defect logs). Phase gate passed.

## Phase 2: Rust OpenCode CLI shim [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: nothing (parallel with Phase 1; handoff still sequential).

- [x] 2.1 Inspect `third_party/opencode/BUILD.bazel`, existing Rust target patterns (`tools/asset_pack/BUILD.bazel`, `third_party/serde_json`), and OpenCode v2 API shapes used by dashboard probes; confirm `serde_json` pin availability.
- [x] 2.2 Add `third_party/opencode/opencode-cli-shim.rs` implementing `--version`, `models [--verbose]`, and `api model.list --param directory=<cwd>` over HTTP/1.1 loopback, Basic auth from `OPENCODE_PASSWORD_FILE`, `OPENCODE_SERVER_URL` override, bounded timeouts, exact stdout/exit semantics, and no shell/extra dependencies.
- [x] 2.3 Add `rust_binary` and `rust_test` targets in `third_party/opencode/BUILD.bazel` with public visibility for the shim binary and comment-free Starlark.
- [x] 2.4 Add deterministic in-file Rust tests (mock `TcpListener`, no real network) covering argument parsing, auth header/password trimming, health version output, model list/verbose output, raw `api model.list` passthrough, HTTP/chunked/error paths, and unknown args; build/verify a static target-platform binary.
- [x] 2.5 Run focused Bazel build/tests, review with `code-review`, log defects, and update this plan with exact verification evidence.

Phase 2 verification evidence (2026-12-27):
- `bazel build //third_party/opencode:opencode_cli_shim` → success (`bazel-bin/third_party/opencode/opencode_cli_shim`).
- `file bazel-bin/third_party/opencode/opencode_cli_shim` → `ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked`.
- ELF program-header inspection (python3; `readelf` is not installed in the sandbox): ELF64 little-endian, `e_machine=183` (AArch64), `PT_INTERP` absent, `PT_DYNAMIC` absent.
- `bazel test //third_party/opencode:opencode_cli_shim_test --nocache_test_results --test_output=errors` → `PASSED`, 16 tests passed.
- `bazel test //third_party:verifier_test --nocache_test_results --test_output=errors` → `PASSED`.
- Manual runs: `./bazel-bin/third_party/opencode/opencode_cli_shim --bogus` → usage on stderr, exit 2; `env -i ./bazel-bin/third_party/opencode/opencode_cli_shim --version` → `OPENCODE_PASSWORD_FILE is not set` on stderr, exit 1; a temporary local Python mock server verified `--version` → `2.6.7\n`, `models` → `p/a\n`, `models --verbose` → `p/a\n{"variants":{"high":{}}}\n`, and raw `api model.list --param directory=/tmp/my dir` with Basic `opencode:secret` auth.
- Review: `code-review` loaded; shim, BUILD targets, and tests inspected across correctness, security, performance, and style; fixed D-02-01 (bounded chunked trailers) during review. No open defects. Phase gate passed.

## Phase 3: Dashboard source pin and shared Rust crate pins [DONE]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `data-schema-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 2 (shared crate pins may interact with shim deps; Phase 1 independent).

- [x] 3.1 Inspect `third_party/README.md`, `third_party/opencode-magic-context`, existing Rust crate packages/extensions, `MODULE.bazel`, and the dashboard `Cargo.lock`/`Cargo.toml`; identify the exact pruned serve-only crate closure and shared-pin bumps.
- [x] 3.2 Create `third_party/magic-context-dashboard` pin metadata (commit archive sha256/prefix, license/README/NOTICE) and module extension exposing the pinned source tree without building upstream workstation features.
- [x] 3.3 Generate (locally, not committed) and add per-crate `third_party/<crate>` packages for the dashboard closure following the existing pin.json + module extension + static `_render_build_file` contract; update shared compatible pins and serde features (`derive`, `raw_value`).
- [x] 3.4 Wire each crate extension and `use_repo` into `MODULE.bazel`; add any required source patches/overlays only where a crate requires build-script replacement (e.g. `libsqlite3-sys` bindings).
- [x] 3.5 Run third_party verifier tests for every new changed package, inspect `MODULE.bazel.lock` changes, review with `code-review`, log defects, and update this plan with verification evidence.

Phase 3 verification evidence (2026-12-27):
- Source pin: `third_party/magic-context-dashboard` pins commit `599f095d31bf8d38c479057794337db349852652`, archive sha256 `6269847319c8ea40ad9f7653c3351b6c098996083992db5d2e299da396238684`, strip prefix `magic-context-599f095d31bf8d38c479057794337db349852652`; `@magic_context_dashboard//:tree` resolves to 5,295 source files including `.cargo/config.toml` and `packages/dashboard/*`.
- Closure: 117 new per-crate third_party packages generated from the dashboard `Cargo.lock` serve-only roots (`axum`, `chrono`, `dirs`, `getrandom`, `lazy_static`, `libc`, `log`, `md5`, `regex`, `reqwest`, `rusqlite`, `serde`, `serde_json`, `sha2`, `tokio`, `tempfile`) with Tauri/tray/plugins/notify/open/windows-process crates excluded; 130 total registered crate packages plus 6 unrelated pre-existing pins. Local generator stayed under `/tmp/opencode/` and was not committed.
- Shared pins: bumped `libc` 0.2.177 -> 0.2.186 and `log` 0.4.28 -> 0.4.33; enabled serde `derive`+`serde_derive` dependency and serde_json `raw_value`; existing shared pins (`cfg_if` 1.0.4, `regex` 1.13.2, `regex_automata` 0.4.19, `regex_syntax` 0.8.12, `aho_corasick` 1.1.5, `memchr` 2.8.4, `serde`/`serde_core`/`serde_derive` 1.0.230, `serde_json` 1.0.157, `itoa` 1.0.19, `zmij` 1.0.23) reconciled to one version; new `serde_derive` package added.
- Crate compatibility: all new extensions use static `_render_build_file`, proc-macro crates load `rust_proc_macro`, `crate_features` reflect resolved features, and `--cap-lints=allow` mirrors Cargo's dependency lint cap; check-cfg flags cover active cfgs. `rustversion` uses a version patch + overlay (`1.92.0` stable); `libsqlite3_sys` patches `src/lib.rs` to include `../sqlite3/bindgen_bundled_version.rs` and exports `sqlite3_sources` for Phase 5 `cc_library`; `openssl` crate package is named `openssl_rs` to avoid colliding with existing C `third_party/openssl`.
- Accepted TLS trade-off: `reqwest` stays on native-tls (`hyper-tls`/`tokio-native-tls`/`openssl`/`openssl-sys`) rather than rustls/ring, so Phase 5 can attach the existing static OpenSSL C libraries via `link_deps`; `openssl-sys` uses its shipped linux bindings and cfg flags (no generated OUT_DIR binding file needed).
- `bazel build //third_party/...` -> success (all new/changed crate targets and source tree built).
- `bazel test //third_party:third_party_verification --nocache_test_results --test_output=errors` -> 173/173 tests pass, including `//third_party:verify_magic_context_dashboard`, the new crate verifier targets (e.g. `verify_axum`, `verify_reqwest`, `verify_rusqlite`, `verify_libsqlite3_sys`, `verify_rustversion`, `verify_serde_derive`, `verify_httpdate`), and changed shared targets `verify_libc`, `verify_log`, `verify_serde`, `verify_serde_json`.
- `MODULE.bazel.lock` updated by Bazel for the added module extensions; review inspected it as generated state only.
- Full-repository `bazel run //tools:verify` / `bazel build //...` was attempted but its unrelated static link steps (`//core/harness_cli:*`, `//core/tools/python_eval:python_eval_suite_test`) were killed (clang++/lld SIGKILL/SIGABRT) by host memory pressure (11.6 GiB host with ~1.4 GiB available); all changed third-party targets build and verify. Defer full canonical rerun to Phase 8.
- Review: `code-review` loaded; fixed D-03-01 (missing `httpdate` from late-activated hyper feature; added package + MODULE wiring) and D-03-02 (manual `mime` pin failed Rust 1.92 deny-warnings lint; added `--cap-lints=allow` to new crate extensions). No open Critical/Major defects. Phase gate passed.

## Phase 4: Dashboard frontend pipeline and generated assets [PENDING]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 3 (source tree pin).

- [ ] 4.1 Inspect `third_party/opencode/source_build` npm assembler/builder patterns and the dashboard `package.json`/`bun.lock`/Vite config; enumerate the locked frontend dependency closure and required Vite config change (root-absolute base stays `/`).
- [ ] 4.2 Add dashboard-local `npm.lock.json` with fixed registry URLs + SRI, Go exec-platform node_modules assembler, and Go exec-platform builder running Bun `generate:config` + `vite build` in a sanitized environment (no shell scripts, no network at build).
- [ ] 4.3 Wire the frontend build rule to emit the Vite `dist/` tree and generated Rust asset module (path/content-type lookup with `include_bytes!`), plus deterministic tests checking the generated module and asset tree.
- [ ] 4.4 Build once with existing Bun 1.4.4; then bump `//third_party/bun` to 1.4.5 per the approved decision, verify `bazel build //...` and focused frontend tests.
- [ ] 4.5 Review with `code-review`, log defects, and update this plan with exact verification evidence.

## Phase 5: Serve-only dashboard Rust build [PENDING]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 3 and Phase 4.

- [ ] 5.1 Inspect `packages/dashboard/src-tauri/src` overlay points: Tauri imports/types in `main.rs`, `commands.rs`, `config.rs`, `build.rs`, `serve/mod.rs` rust-embed usage, and runtime deps; define the minimal source overlay tree.
- [ ] 5.2 Add the serve-only overlay: small `main.rs` requiring `--serve` with unchanged serve flags; strip Tauri attributes/types via overlay; replace rust-embed with generated asset module; remove browser launch/`open`; minimal axum features; required runtime deps (`reqwest` for embedding probe, etc.) with static target-platform support.
- [ ] 5.3 Add Bazel `cc_library` for bundled SQLite from `libsqlite3-sys` source with `-DSQLITE_DEFAULT_MEMSTATUS=0`, attach via `link_deps`, and overlay libsqlite3-sys bindings as needed.
- [ ] 5.4 Add the dashboard `rust_binary` target and focused tests (CLI arg behavior, handler/DB read smoke tests, generated asset serving) plus build the static aarch64 musl binary; verify no desktop/Tauri/GTK/WebKit dependencies remain.
- [ ] 5.5 Review with `code-review`, log defects, and update this plan with exact verification evidence.

## Phase 6: Dashboard container image and rootfs [PENDING]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 2 (shim) and Phase 5 (dashboard binary).

- [ ] 6.1 Inspect `core/BUILD.bazel` image/rootfs patterns and `oci_image`/`oci_load` definitions; decide minimal dashboard rootfs contents, env, entrypoint, and filesystem ownership/modes.
- [ ] 6.2 Add minimal `dashboard_rootfs` and `//core:dashboard_image` (arm64 OCI) containing the dashboard binary, shim at `/bin/opencode-cli-shim` with symlink `/bin/opencode`, CA certs, empty dirs, and required env (`PATH`, `HOME`, `MAGIC_CONTEXT_STORAGE_DIR=/data`, `MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log`, XDG dirs); no `/bin/sh`/shell.
- [ ] 6.3 Add image/rootfs tests verifying layer files, symlink, static binaries, env/entrypoint, absence of shell/GTK/WebKit, and presence of shim; wire `oci_load`/`filegroup` naming consistent with existing images.
- [ ] 6.4 Build `//core:dashboard_image` and focused tests; inspect image tar contents and metadata; review with `code-review`, log defects, update this plan with exact verification evidence.

## Phase 7: Systemd service, deploy wiring, and documentation [PENDING]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `data-schema-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phase 6.

- [ ] 7.1 Inspect `systemd/harness-opencode.service`, `deploy/` staging/import/check paths, deployment archive layout, and credential helpers; map dashboard additions and log env changes.
- [ ] 7.2 Add `systemd/harness-dashboard.service`: `ctr run --net-host`, dashboard image, bind mounts (`data`→`/data`, `config`→`/config`, `dev`→`/root/dev`, `state`→`/state`), `LoadCredentialEncrypted=opencode-password`, read-only credential mount `/run/opencode-password`, `OPENCODE_PASSWORD_FILE=/run/opencode-password`, and `MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log`; keep `SHELL` unset.
- [ ] 7.3 Update `systemd/harness-opencode.service` to set `MAGIC_CONTEXT_LOG_PATH=/state/logs/magic-context.log`; update deploy to build/stage/import/check the dashboard image and unit, idempotently provision `/var/lib/opencode/data/dashboard-token` (0600 root-owned, random 32+ URL-safe chars, never overwrite valid existing), and keep token secret redacted.
- [ ] 7.4 Update docs (`deploy/README.md`, `docs/opencode-config-migration.md`, dashboard/opencode READMEs as needed, opencode-proxy route docs if not already complete) and add focused deploy/unit tests; verify exact commands.
- [ ] 7.5 Review with `code-review`, log defects, and update this plan with exact verification evidence.

## Phase 8: Final verification and defect audit [PENDING]
Implementation skills to load before editing: `code-philosophy`, `internal-logic-philosophy`, `api-contracts-philosophy`, `concurrency-philosophy`, `testing-philosophy`. Review skill: `code-review`.
Depends on: Phases 1–7.

- [ ] 8.1 Run canonical Harness verification (`bazel build //...` and focused/canonical tests per `AGENTS.md`, plus `bazel run //tools:verify` where applicable) and `opencode-proxy` `go test ./...`; record exact results and any environment-only blocks.
- [ ] 8.2 Audit changed files for ownership/modes (`999:992`, dirs `0770`, files `0660`), comment-free sources, no shell scripts added, no `WORKSPACE`, no secrets, no unintended files, and no commits/tags/pushes/deploys.
- [ ] 8.3 Synchronize `.ralph/.../implementation-plan.md` and `docs/plans/2026-12-27-magic-context-dashboard.md` plus defect logs; validate every phase gate and record final status.
- [ ] 8.4 Present final report with changed files, verification evidence, defect status, and any remaining blockers.

## Notes
- 2026-12-27: Design settled through grilling rounds; all decisions above were grounded in repository/source inspection. See `docs/plans/2026-12-27-magic-context-dashboard.md`.
