# Defect Log — Magic Context dashboard serve deployment

Use IDs `D-<phase>-NN` (for example `D-01-01`). Each entry records severity, category, file/line, root cause, fix, and status. If a phase finds nothing, write `No defects found.` plus what was checked. Critical/Major defects block the next phase.

## Phase 1
No defects found. Reviewed the Phase 1 diff (`config.go`, `config_test.go`, `local.go`, `local_test.go`, `main.go`, `integration_test.go`, `config.example.json`, `README.md`) across correctness, security, performance, and style: `routes` map normalization and duplicate rejection, host/upstream validation, Host and same-origin Origin rewrite rules, `--opencode-url` fallback, request/body/status/error passthrough, no hardcoded dashboard values, no added comments, ownership/modes, and unchanged tunnel/limits behavior. Verification: `gofmt` clean, `go vet ./...` clean, `go test ./...` passed.

## Phase 2
- D-02-01 (Minor, Robustness) — `third_party/opencode/opencode-cli-shim.rs` chunked-trailer loop had no cumulative byte bound, so a server could stream unbounded trailer lines. Fixed during review by capping total trailer bytes at `MAX_HEADER_BYTES`; regression test `chunked_trailers_are_bounded` covers the failure. No other defects found: reviewed CLI args/exit codes, Basic auth/password handling and leakage, HTTP status/error paths, timeouts, Content-Length/chunked/EOF parsing, model filtering/variant JSON, URL/path encoding, comment-free sources, minimal deps (`serde_json` only), and ownership/modes.

## Phase 3
- D-03-01 (Major, Correctness) — The local closure generator only processed each crate's features when first queued; features added later by another crate (`hyper` `server` activating optional `httpdate`) were never expanded, so the first `bazel build //third_party/...` failed with unresolved import `httpdate` in `hyper-1.10.1`. Fixed by requeuing crates when new features are activated, regenerating the closure, adding `third_party/httpdate` and its `MODULE.bazel` extension/use_repo. Build then passed. Status: fixed.
- D-03-02 (Minor, Compatibility) — The manual `mime` 0.3.17 pin was compiled with the crate's `#![deny(warnings)]`; Rust 1.92's new `mismatched_lifetime_syntaxes` lint made compilation fail because Cargo normally caps registry-dependency lints. Fixed by adding `--cap-lints=allow` to every new crate extension's `rustc_flags`; `bazel build //third_party/...` passed. Status: fixed.
No open code defects. Verification review checked pin/extension/BUILD contract, source archive provenance, shared pin versions, feature/dependency closure, build-scriptless patches (`rustversion`, `libsqlite3_sys`), comment-free generated sources, ownership/modes, and no committed generator/extracted tree. Full-repository `bazel run //tools:verify` was blocked by host-memory linker kills in unrelated `//core/harness_cli` / `//core/tools/python_eval` static links, not by changed third-party targets; deferred to Phase 8.

## Phase 4
No defects logged yet.

## Phase 5
No defects logged yet.

## Phase 6
No defects logged yet.

## Phase 7
No defects logged yet.

## Phase 8
No defects logged yet.
