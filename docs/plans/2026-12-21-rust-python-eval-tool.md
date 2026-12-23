---
status: in-progress
phase: 2
updated: 2026-12-21
---

# Implementation Plan — Rust `python_eval` tool plugin over embedded libpython 3.15

## Goal
Expose a compile-time `core/framework::Tool` plugin at `//core/tools/python_eval:python_eval` that evaluates model-authored Python 3.15.2 translation units in an embedded static libpython worker with a declarative restriction layer and a structured JSON result contract.

## Context & Decisions
| Decision | Rationale | Source |
|----------|-----------|--------|
| Tool lives at `//core/tools/python_eval:python_eval` as a `rust_library` (`crate_name = "python_eval"`, edition 2024) implementing `core/framework::Tool`; tool name `python_eval`; no host binary wiring in this plan | Matches the compile-time Rust plugin model in `core/framework/src/tools.rs` and the agreed package path | Design session Q1, Q14; `core/framework/src/tools.rs`, `core/framework/BUILD.bazel` |
| The plan is gated on the active OpenCode v2.6.6 deployment; Phase 1 verifies the completed prebuilt v2.6.6 stable-password rollout (`f27ec15`, `docs/plans/2026-12-21-opencode-stable-password-prebuilt-v2.6.6.md`) before any new work; source-auth materials are historical/superseded | The active checkout pins the prebuilt v2.6.6 release archive and uses the stable `opencode-password` credential; source-build/auth-off targets are preserved `manual` material and are not required | User decision (option 1); `third_party/opencode/pin.json`, `third_party/opencode/BUILD.bazel`, `systemd/harness-opencode.service` |
| Required `version` argument accepts exactly `"3.15.2"`; the tool parameters JSON schema declares `"enum": ["3.15.2"]` with a description naming the supported version so the model can discover it from the tool definition; mismatch/malformed arguments return plain `ToolResult::error` text naming the supported version, while code execution returns the JSON envelope | `third_party/cpython/pin.json` pins CPython `3.15.2+20261201`; no multi-version dispatch in this plan; schema `enum` provides static discovery and synthetic `sys.version_info` provides in-code discovery | Design session Q5, Q41, version-discovery session; `third_party/cpython/pin.json` |
| Execution model is full module execution (`Py_file_input`), not expression-only `eval`; top-level statements/imports/definitions are allowed | User requested full Python translation units | Design session Q3; `https://docs.python.org/3/c-api/veryhigh.html` |
| In-process worker thread: statically linked libpython inside the host process, one dedicated OS thread owning one persistent CPython interpreter, calls serialized over bounded channels, `parallel_safe() == true` is false | User accepted the in-process/soft-sandbox security landscape (user code may launch child processes via `subprocess`/`os`); fresh namespace per call; no cross-call user variables | Design session Q4, Q8, Q11; subprocess decision update |
| Security model is explicitly a soft sandbox, **not a security boundary**: model code shares the host process uid/env/filesystem/network, child processes launched via `subprocess`/`os` inherit the same host context and are outside the Python restriction layer, an infinite C call cannot be killed, and a CPython crash kills the host; the tool description and README must state this | In-process embedding cannot provide process isolation; module decorators/import gate/audit hooks reduce accidents but are bypassable via object traversal | Design session Q4, Q8, Q26, Q34 |
| `third_party/cpython` preserves `lib/python3.15/config-3.15-aarch64-linux-musl` and `include/python3.15`, exposes stable `:libpython` and `:python_headers` targets, and adds a link+run smoke test; direct linking of the LTO bitcode archive is attempted first, fallback is same-release non-LTO `static-full` re-pin then pinned-LLVM lowering | The archive’s `libpython3.15.a` is LLVM bitcode (`lto+static-full`) and current pruning deletes the config dir; hermetic-only build rule requires validating link compatibility with the pinned toolchains | Design session Q7, Q38; `third_party/cpython/cpython-module-extension.bzl`, `third_party/cpython/pin.json`, `/cache/bazel/.../external/+cpython+cpython/lib/python3.15/build-details.json` |
| The resulting binary is statically linked and self-contained with **no external Python/stdlib files** at runtime: the pruned stdlib tree is packaged hermetically as `//third_party/cpython:stdlib_archive`, embedded in the Rust crate, loaded through a Linux `memfd` + isolated `PyConfig` `module_search_paths` (`/proc/self/fd/<fd>`, `site_import=0`, `use_environment=0`, `write_bytecode=0`, no temp extraction/`PYTHONHOME`/runfiles lookup); preferred memfd/zipimport mechanism has an in-memory importer/frozen-module fallback validated in Phase 4 | User requires a self-contained binary with no dependency on external Python/CPython stdlib files; explicit model-code filesystem access remains allowed by policy | User self-contained requirement; design session continuation; `third_party/cpython/cpython-module-extension.bzl` |
| Rust shim uses direct minimal CPython C-API `extern "C"` FFI with no PyO3/bindgen; config `PythonEvalConfig { timeout, output_cap_bytes }` with defaults `5s` and `16 KiB` (no `stdlib_path`); isolated `PyConfig` init on the worker thread; best-effort `Py_FinalizeEx` on worker drop | Keeps the hermetic crate graph small (framework + serde_json only), avoids build-time binding generators, and keeps the runtime self-contained | Design session Q39; user self-contained requirement; `core/framework/BUILD.bazel`, `third_party/rust/pins.json` |
| Result contract is a JSON string in `ToolResult.content`: `{"ok", "result", "stdout", "stderr", "exception", "truncated", "timed_out"}`; trailing top-level `ast.Expr` value reported as capped `repr(value)` (`null` if no trailing expression, `"None"` for a `None` value); per-stream 16 KiB UTF-8-safe head+tail cap; harness frames stripped from tracebacks; `is_error = true` on compile/runtime/timeout/blocked import | Deterministic model/host parsing and bounded output | Design session Q13, Q40; `core/framework/src/types.rs` (`ToolResult` is text + bool), `core/framework/src/history.rs` (elision) |
| Timeout is default 5 s, configurable, enforced by a Python line-trace hook raising `TimeoutError`; blocked C calls may not interrupt; unresponsive worker is poisoned after a short grace period and later calls fail until plugin recreated; no OS rlimits and no framework cancellation support | Rust threads cannot be killed; in-process rlimits are process-wide | Design session Q12; `core/framework/src/tools.rs` (`execute` has no cancellation token) |
| Restriction layer = declarative synthetic-module decorators (`keep`/`drop`/`replace`/`wrap`) + user-namespace allowlist imported gate + global denied-module import hook + `sys.addaudithook` for canonical-path `*.env`/`*.env.*` read denial, thread-creation denial, and global denied-module imports (child-process/subprocess launching is allowed); real stdlib modules remain untouched for internals | Decorators shape the model-visible API; the audit hook enforces cross-cutting rules through alternate APIs; internal stdlib imports stay functional | Design session Q9, Q15, Q18, Q32, Q33, Q35 |
| Module policy is an explicit allowlist (Tier A + Tier B + approved Q20/Q22/Q23/Q24 modules) with denied modules listed below; built-in C modules are classified by name via an inventory test; `sys` and `io` are synthetic facades; `os` is a synthetic module with process-launch/management functions restored and sanitized `environ` | User selected expanded filesystem/network/compression/DB surface and later allowed child-process/subprocess launching, while still denying threading/multiprocessing, pickle-family, ctypes, import machinery, and server modules | Design session Q16, Q17, Q19, Q20, Q21, Q22, Q23, Q24, Q25, Q26, Q27, Q28, Q29, Q30 |
| `os.environ` is a sanitized snapshot mapping dropping keys containing `KEY`, `TOKEN`, `SECRET`, `PASSWORD`, `PASSWD`, `CREDENTIAL`, `AUTH`, `COOKIE`, `PRIVATE`, plus `CREDENTIALS_DIRECTORY` and `HOME`; writes rejected/copy-only; no host env mutation | In-process env mutation would affect the host; shadow sanitization is defense-in-depth only | Design session Q31, Q37 |
| Every phase is bounded to one context window and must include implementation, verification, code review, and defect classification/logging as `D-<phase>-NN` entries in `docs/plans/2026-12-21-rust-python-eval-tool-defects.md`; fixes require a failing regression test first | User requirement; testing/code-review philosophy | Design session Q42; `docs/plans/2026-12-21-rust-python-eval-tool-defects.md` |

## Settled Contracts

### Python module policy
User-visible imports are gated by an explicit allowlist; every non-listed module (including built-in C modules) raises a clear `ImportError` naming the blocked module. `xml` is allowed only as `xml.etree.ElementTree`.

Allowlist (grouped):
- Pure compute/data: `math`, `cmath`, `statistics`, `decimal`, `fractions`, `random`, `itertools`, `functools`, `operator`, `collections`, `collections.abc`, `heapq`, `bisect`, `array`, `copy`, `copyreg`, `json`, `re`, `string`, `stringprep`, `textwrap`, `difflib`, `unicodedata`, `base64`, `binascii`, `hashlib`, `hmac`, `struct`, `codecs`, `csv`, `datetime`, `calendar`, `enum`, `dataclasses`, `typing`, `abc`, `numbers`, `pprint`, `traceback`, `warnings`, `contextlib`, `contextvars`, `types`, `weakref`, `keyword`, `ast`, `token`, `opcode`, `dis`, `graphlib`, `reprlib`, `quopri`, `ipaddress`, `shlex`, `configparser`, `html`, `html.parser`, `html.entities`, `xml.etree.ElementTree`, `argparse`, `__future__`, `colorsys`, `annotationlib`, `tomllib`, `getopt`, `optparse`, `symtable`, `this`, `__hello__`.
- Tier B: `secrets`, `uuid`, `logging`, `unittest`, `doctest`, `io` (facade), `time`, `fnmatch`.
- Filesystem/OS (with `os` facade): `os` (facade exposing process-launch/management functions `system`, `popen`, `exec*`, `spawn*`, `fork*`, `kill*`; keeps `_exit`/`abort` dropped; sanitized `environ`; `putenv`/`unsetenv`/`getenv` limited to the copy), `posixpath`, `ntpath`, `genericpath`, `pathlib`, `shutil`, `tempfile`, `glob`, `fileinput`, `linecache`, `tokenize`, `mmap`, `filecmp`, `sysconfig`, `platform`, `locale`, `gettext`, `mimetypes`, `stat`, `inspect`, `zoneinfo`.
- Network/client: `socket`, `ssl`, `http` client modules (deny `http.server`), `urllib` full package, `ftplib`, `imaplib`, `smtplib`, `poplib`, `email`, `xmlrpc.client`.
- Compression/database/archive: `dbm`, `sqlite3`, `zipfile`, `tarfile`, `gzip`, `bz2`, `lzma`, `zipapp`, `wave`, `plistlib`, `mailbox`.
- Synthetic facades: `sys` exposing only `version`, `version_info`, `platform`, `maxsize`; `io` exposing only `StringIO`/`BytesIO` (and safe in-memory helpers); `importlib` exposing a policy-checking `import_module` facade plus the full `importlib.util` submodule (other submodules denied).

Denylist (direct and global where noted):
- Builtins removed from user globals: `open`, `exec`, `eval`, `compile`, `input`, `breakpoint`, `help`, `exit`, `quit`; custom `__import__` installed; core computation builtins and introspection builtins (`getattr`, `setattr`, etc.) remain.
- Child-process launching: `subprocess` (allowed; child processes inherit host uid/filesystem/network and default environment, outside the Python restriction layer).
- Concurrency/process/profiling (denied; except `subprocess` above): `threading`, `_threading_local`, `multiprocessing`, `concurrent`, `asyncio`, `selectors`, `socketserver`, `queue`, `sched`, `signal`, `resource`, `pty`, `tty`, `curses`, `termios`, `fcntl`, `timeit`, `trace`, `tracemalloc`, `cProfile`, `profile`, `pstats`, `codeop`, `code`, `bdb`, `pdb`, `cmd`, `_pyrepl`, `turtle`, `antigravity`, `getpass`, `__phello__`.
- Import machinery / packaging / exec helpers: `zipimport`, `pkgutil`, `modulefinder`, `runpy`, `site`, `venv`, `ensurepip`, `pydoc`, `rlcompleter`, `py_compile`, `compileall`, `tabnanny` (`importlib` is allowed through its `import_module` facade and the full `importlib.util` submodule).
- Serialization/FFI/web servers: `pickle`, `shelve`, `pickletools`, `marshal`, `ctypes`, `netrc`, `webbrowser`, `wsgiref`, `xmlrpc.server`, `http.server`.
- Globally denied imports (also enforced by the global import hook): `pickle`, `shelve`, `pickletools`, `marshal`, `multiprocessing`, `ctypes`, `zipimport`.
- Built-in C modules not explicitly allowed are denied by name (inventory test enumerates `sys.builtin_module_names`; `posix` and other aliases must not bypass the `os` facade).

### Self-contained runtime
- The linked tool/host binary must be statically linked and have no runtime dependency on external Python interpreter or CPython stdlib files: no `stdlib_path`, no `PYTHONHOME`/env search, no runfiles/stdlib path lookup, no temp extraction.
- `//third_party/cpython:stdlib_archive` packages the required pruned stdlib tree hermetically (deterministic zip; runtime-required modules + allowlisted modules). `core/tools/python_eval` embeds the archive bytes at compile time.
- Worker init creates a Linux `memfd` containing the embedded zip, sets isolated `PyConfig` fields (`use_environment = 0`, `site_import = 0`, `write_bytecode = 0`, `module_search_paths` pointing at `/proc/self/fd/<fd>`), and keeps the interpreter fully in memory. If memfd + zipimport is unreliable, fall back to an in-memory importer/frozen-module mechanism and validate it before Phase 4 completion.
- Verification must run the tool in an isolated empty working directory with cleared `PYTHON*` env and no Python installation/stdlib files present, proving startup, allowed imports, and evaluation work from the embedded archive. Explicit model-code filesystem access remains allowed by policy and is distinct from the binary's own runtime dependencies.

### File/operation policy
- Audit hook canonicalizes paths (resolving symlinks) and denies reads matching `*.env` or `*.env.*` on basename or full path; writes to those and all other paths remain allowed.
- Credential locations (`/root/.ssh/**`, `**/.netrc`, `/etc/opencode/credentials/**`) are **not** denied by policy; full host filesystem read/write is accepted and must be documented as part of the soft-sandbox warning.
- Audit hook denies thread creation events globally: `_thread.start_new_thread` (blocking `logging.threading.Thread.start()` even when reached via module attributes). Child-process/subprocess launching (`os.system`, `os.exec*`, `os.fork`, `os.posix_spawn`, `os.spawn*`, `subprocess.Popen`) is allowed; network connects stay allowed. Subprocesses inherit host context and are outside Python-level restrictions; document this in the soft-sandbox warning.
- `time.sleep` and long C-level operations are documented as non-interruptible by the line-trace timeout.

### Tool schema and version discovery
- `name()` returns `"python_eval"`.
- `parameters()` returns a JSON object schema with required string properties `version` and `code`; `version` declares `"enum": ["3.15.2"]` and a description that names `3.15.2` as the only supported Python version, so the model can discover the available interpreter version from the tool definition before calling it.
- `description()` names the supported Python version (`3.15.2`), full module execution, JSON result envelope, default limits, disabled capabilities, and the soft-sandbox warning.
- Version validation errors name the supported version (`3.15.2`); evaluated code can inspect `sys.version`/`sys.version_info` through the synthetic `sys` facade for runtime discovery.

### Result and error contract
- Version/argument validation errors: plain `ToolResult::error("python_eval: ...")` (no JSON envelope).
- Code execution result: JSON string in `ToolResult.content` with fields:
  - `ok`: bool
  - `result`: string or null (trailing top-level expression `repr`, capped; null when no trailing expression; `"None"` for a `None` value)
  - `stdout`: string (capped)
  - `stderr`: string (capped)
  - `exception`: null or `{"type", "message", "traceback"}` (harness frames stripped)
  - `truncated`: `{"stdout": bool, "stderr": bool}`
  - `timed_out`: bool
  - `is_error = true` on compile error, runtime exception, timeout, or blocked import.
- Output and result caps use UTF-8-safe head+tail elision consistent with `core/framework/src/history.rs`; default 16 KiB per stream, configurable.
- Worker poisoning: after timeout, if the worker does not acknowledge within a 250 ms grace window, mark it poisoned; subsequent calls return a clear error (`is_error = true`) until the plugin is recreated.

## Phase 1: Verify OpenCode v2.6.6 stable-password prerequisite [COMPLETE]
**Phase prompt:** Act as the implementing agent for this phase only. Before editing, load the relevant skills with the `skill` tool: `plan-protocol`, `code-philosophy`, `testing-philosophy`, and `code-review`; follow their guidance. Implement the gate, verify it, review it, and classify/log defects as `D-1-NN` in `docs/plans/2026-12-21-rust-python-eval-tool-defects.md`. Do not begin Phase 2 work if the gate fails.

**Files in scope:** read-only inspection of `docs/plans/2026-12-21-opencode-stable-password-prebuilt-v2.6.6.md`, `.ralph/20261221T174937Z-opencode-v2.6.6-source-auth/implementation-plan.md` (historical context), `third_party/opencode/pin.json`, `third_party/opencode/BUILD.bazel`, `third_party/opencode/README.md`, `MODULE.bazel`, `systemd/harness-opencode.service`, `core/opencode_mount_test.go`, `core/opencode_deployment_auth_test`, and `third_party/verifier_test.go`; this plan and the defect log only.

**Implementation**
- [x] 1.1 Verify the active OpenCode v2.6.6 prebuilt/stable-password prerequisite: `pin.json` is `2.6.6` prebuilt release archive; `//third_party/opencode:opencode` resolves to `@opencode//:opencode_bin`; README states stable-password/prebuilt behavior with `OPENCODE_AUTH` inactive; deployment uses the `opencode-password` credential mounted at `/run/opencode-password` with `OPENCODE_PASSWORD_FILE` and no `OPENCODE_AUTH`; historical `manual` source-build/auth-off material is not required; record exact evidence in Notes.
- [x] 1.2 Gate passed: mark Phase 1 complete and keep the plan `status: in-progress, phase: 2`; if missing, mark `status: blocked` with the missing evidence and stop without modifying OpenCode files.
- [x] 1.3 Phase 1 gate closed after user accepted option 1 (active prebuilt v2.6.6 stable-password rollout satisfies the prerequisite).

**Verification**
- [x] 1.4 Run `bazel test //third_party:verifier_test --nocache_test_results --test_output=errors` and `bazel test //core:opencode_deployment_auth_test --nocache_test_results --test_output=errors`; record results. Do not use the preserved `manual` source-build auth test as a gate.

**Review**
- [x] 1.5 Review the evidence against the active prebuilt/stable-password rollout, not the superseded source-auth materials; confirm no files were edited outside this plan/defect log.

**Defect classification and logging**
- [x] 1.6 Reconcile any gate issue with `D-01-NN`; close all Critical/Major before Phase 2. Gate decision accepted; Phase 2 unblocked.

## Phase 2: Expose pinned libpython and Python headers [PENDING]
**Phase prompt:** Act as the implementing agent for this phase only. Before editing, load the relevant skills with the `skill` tool: `code-philosophy`, `internal-logic-philosophy`, `testing-philosophy`, and `code-review`; follow their guidance. Implement the libpython/headers targets and smoke test, verify with hermetic commands, review the change, and classify/log defects as `D-2-NN` in `docs/plans/2026-12-21-rust-python-eval-tool-defects.md`.

**Files in scope:** `third_party/cpython/cpython-module-extension.bzl`, `third_party/cpython/BUILD.bazel`, `third_party/cpython/README.md` (provenance note if needed), `third_party/verifier.go`/`third_party/verifier_test.go` only if pin/extension checks require it, new smoke test under `third_party/cpython/`, and a source file for the smoke test.

**Implementation**
- [ ] 2.1 Extend `_prune_stdlib` to preserve `lib/python3.15/config-3.15-*` (so the real `libpython3.15.a` and `lib/libpython3.15.a` symlink remain valid) and preserve `include/python3.15`; keep the existing `:interpreter`, `:stdlib`, `:runtime_files` targets working.
- [ ] 2.2 Generate stable external targets in `@cpython`: `python_headers` (`cc_library` with `hdrs = glob(["include/python3.15/**"])`, `includes = ["include/python3.15"]`), `libpython` (`cc_import`/`cc_library` with the static archive and `:python_headers`, plus any required system link flags), and expose public `:libpython` and `:python_headers` aliases in `third_party/cpython/BUILD.bazel` with the same platform-select pattern as existing aliases.
- [ ] 2.3 Add a Bazel `cc_binary`/`cc_test` smoke target that links `:libpython` and `:python_headers`, initializes CPython via `Py_InitializeEx(0)`, verifies `sys.version_info[:3] == (3, 15, 2)`, evaluates a computation, and exits 0. If direct linking fails due to LLVM bitcode/toolchain mismatch, apply the agreed fallback order: first re-pin a same-release non-LTO `static-full` archive (verify upstream asset and SHA-256, update `pin.json` provenance), otherwise lower the bitcode with the pinned LLVM toolchain in a hermetic build action; never use host clang/llvm tools or shims.
- [ ] 2.4 Document provenance and the exact link flags in `third_party/cpython/README.md`; keep Starlark comment-free.

**Verification**
- [ ] 2.5 Run `bazel build //third_party/cpython:libpython //third_party/cpython:python_headers //third_party/cpython:libpython_smoke_test` (adjust target name to the smoke target added) and `bazel test //third_party/cpython:libpython_smoke_test --nocache_test_results`; confirm no host tool/shim/network dependency via `bazel aquery` on the build actions.
- [ ] 2.6 Run `bazel test //third_party:verifier_test --nocache_test_results` and confirm existing cpython interpreter/stdlib targets still build.

**Review**
- [ ] 2.7 Review the extension/pruning changes for dangling symlinks, deterministic extraction, preserved stdlib allowlist behavior, ownership/modes (999:992, 0770 dirs, 0660 files), comment-free Starlark, and hermeticity (no host tools, no WORKSPACE).

**Defect classification and logging**
- [ ] 2.8 Log any defect as `D-2-NN` with severity, evidence, root cause, fix, and regression test; close all Critical/Major before Phase 3.

## Phase 3: Embedded Python stdlib archive [PENDING]
**Phase prompt:** Act as the implementing agent for this phase only. Before editing, load the relevant skills with the `skill` tool: `code-philosophy`, `internal-logic-philosophy`, `testing-philosophy`, and `code-review`; follow their guidance. Implement the hermetic embedded stdlib archive target and verification, review it, and classify/log defects as `D-3-NN` in `docs/plans/2026-12-21-rust-python-eval-tool-defects.md`.

**Files in scope:** `third_party/cpython/cpython-module-extension.bzl`, `third_party/cpython/BUILD.bazel`, a new hermetic archive-packaging rule/tool (prefer an in-repo Go tool plus Bazel rule under `tools/` or `third_party/cpython/`), `third_party/cpython/README.md`, new archive verification test, and this plan/defect log.

**Implementation**
- [ ] 3.1 Add a hermetic deterministic zip archive target containing the pruned `lib/python3.15` standard-library tree needed by the embedded interpreter: runtime-required modules (`encodings`, `importlib`, `os`, `io`, etc.) and approved allowlisted modules; exclude files not needed at runtime, host binaries, and any dependency on host zip/tar/python tools. Use fixed entry order/timestamps/modes and expose it as `@cpython//:stdlib_archive` plus a public `//third_party/cpython:stdlib_archive` alias.
- [ ] 3.2 Add a Bazel-native archive verification test that checks zip validity, deterministic digest/build, required module entries (including `encodings`, `importlib`, `os`, `io`, `json`, `math`, `ast`, `traceback`), absence of unsafe/duplicate paths, and exclusion of globally denied modules where not required internally; confirm the build action has no host tools/network.
- [ ] 3.3 Document the archive format, contents policy, and deterministic provenance in `third_party/cpython/README.md`; keep Starlark comment-free.

**Verification**
- [ ] 3.4 Run `bazel build //third_party/cpython:stdlib_archive` and `bazel test //third_party/cpython:stdlib_archive_test --nocache_test_results` (adjust to the target name added); inspect `bazel aquery` for no host zip/tar/python/shell dependency; rerun `bazel test //third_party:verifier_test --nocache_test_results` and the Phase 2 libpython smoke test.

**Review**
- [ ] 3.5 Review archive determinism, required/excluded content, hermetic packaging, public target/README accuracy, ownership/modes (999:992, 0770 dirs, 0660 files), and comment-free Starlark.

**Defect classification and logging**
- [ ] 3.6 Log defects as `D-3-NN` with evidence and regression tests; close all Critical/Major before Phase 4.

## Phase 4: Rust FFI worker and embedded stdlib execution [PENDING]
**Phase prompt:** Act as the implementing agent for this phase only. Before editing, load the relevant skills with the `skill` tool: `code-philosophy`, `api-contracts-philosophy`, `internal-logic-philosophy`, `concurrency-philosophy`, `testing-philosophy`, and `code-review`; follow their guidance. Implement the embedded-stdlib FFI worker and basic execution/result semantics, verify, review, and log defects as `D-4-NN`.

**Files in scope:** new `core/tools/python_eval/BUILD.bazel`, `core/tools/python_eval/src/lib.rs`, `core/tools/python_eval/src/ffi.rs`, `core/tools/python_eval/src/worker.rs`, `core/tools/python_eval/src/harness.py`, `core/tools/python_eval/tests/` (new), and this plan/defect log.

**Implementation**
- [ ] 4.1 Add a `rust_library` target `//core/tools/python_eval:python_eval` (crate `python_eval`, edition 2024) depending on `//core/framework:framework`, `//third_party/serde_json:serde_json`, and `//third_party/cpython:libpython`/`:python_headers` (link via a small native `cc_library` wrapper if required by rules_rs); embed `//third_party/cpython:stdlib_archive` as compile-time data (`compile_data` + `include_bytes!`/asset env path; no runtime file path); new files owned 999:992, dirs 0770, files 0660.
- [ ] 4.2 Implement direct minimal C-API FFI declarations in `ffi.rs` (no PyO3/bindgen) and an isolated `PyConfig`-based interpreter initialization on a dedicated OS worker thread using `PythonEvalConfig { timeout: Duration (5s default), output_cap_bytes: usize (16 KiB default) }` with **no `stdlib_path`**: create a Linux `memfd` from the embedded stdlib zip and init with `use_environment=0`, `site_import=0`, `write_bytecode=0`, and `module_search_paths` at `/proc/self/fd/<fd>` (no external files, no temp extraction); if memfd/zipimport fails validation, implement the documented in-memory importer/frozen-module fallback; keep all CPython calls on that thread and use `PyGILState_Ensure`/`Release` defensively.
- [ ] 4.3 Implement the worker channel protocol with bounded channels (`sync_channel`), request/reply messages, serialized execution, poison-on-unresponsive behavior with a 250 ms grace window, `Drop` shutdown joining the worker and best-effort `Py_FinalizeEx` (including memfd cleanup).
- [ ] 4.4 Implement the embedded `src/harness.py` bootstrap (`include_str!` with compile_data) that runs user code in a fresh namespace per call using `Py_file_input` module execution, captures stdout/stderr via `StringIO`, captures a trailing top-level `ast.Expr` value as `repr`, formats exceptions with harness frames stripped, enforces the configurable line-trace timeout, and returns primitives/strings to Rust via the C API.
- [ ] 4.5 In Rust, serialize the JSON result envelope with `serde_json` (`ok`, `result`, `stdout`, `stderr`, `exception`, `truncated`, `timed_out`), apply the 16 KiB UTF-8-safe head+tail caps, validate exact `version == "3.15.2"` (plain error for mismatch/malformed arguments naming supported version `3.15.2`), and expose a minimal crate API used by later phases (`PythonEvalTool` constructor can be added in Phase 6, but `PythonEvalConfig` and execution entry point must exist here).

**Verification**
- [ ] 4.6 Add and run `bazel test //core/tools/python_eval:... --nocache_test_results` covering: version validation pass/fail with mismatch error naming supported version `3.15.2`; full translation unit with imports/defs/top-level statements; stdout/stderr capture; trailing expression `repr` (`null` vs `"None"`); compile error; runtime exception envelope with stripped traceback; infinite-loop timeout and worker poison behavior; output cap/truncation; UTF-8-safe elision; serialized calls and `parallel_safe() == false`; worker shutdown; and a **self-contained runtime test** run from an empty temp cwd with `PYTHON*` env cleared and no external Python/stdlib path that imports allowed modules (`encodings`, `json`, `math`, `ast`, etc.) and evaluates a translation unit successfully from the embedded archive.
- [ ] 4.7 Run `bazel build //core/tools/python_eval:python_eval` and inspect link inputs/`bazel aquery` for no host tools/dynamic Python/external stdlib path; confirm tests use no runfiles/stdlib filesystem lookup and do not touch live host services.

**Review**
- [ ] 4.8 Review FFI safety (types, ownership, error paths, null checks), thread/channel bounds, timeout/poison transitions, memfd/embedded-stdlib lifecycle and fallback, comment-free Rust/Starlark, ownership/modes, and test determinism.

**Defect classification and logging**
- [ ] 4.9 Log defects as `D-4-NN` with failing regression tests; close all Critical/Major before Phase 5.

## Phase 5: Restriction layer (decorators, import gate, audit hook, env) [PENDING]
**Phase prompt:** Act as the implementing agent for this phase only. Before editing, load the relevant skills with the `skill` tool: `code-philosophy`, `internal-logic-philosophy`, `concurrency-philosophy`, `testing-philosophy`, and `code-review`; follow their guidance. Implement the complete restriction layer, verify, review, and log defects as `D-5-NN`.

**Files in scope:** `core/tools/python_eval/src/harness.py`, new policy data/constants in `core/tools/python_eval/src/` (and `src/ffi.rs`/`worker.rs` only for needed plumbing), new `core/tools/python_eval/tests/restrictions_test.rs` or equivalent, `core/tools/python_eval/BUILD.bazel`, this plan/defect log.

**Implementation**
- [ ] 5.1 Add the declarative module-policy table and synthetic-module decorator factory (`keep`/`drop`/`replace`/`wrap`); decorate `os` (expose process-launch/management functions `system`, `popen`, `exec*`, `spawn*`, `fork*`, `kill*`; keep `_exit`/`abort` dropped; sanitized `environ`), provide synthetic `sys` facade (`version`, `version_info`, `platform`, `maxsize`), synthetic `io` facade (`StringIO`/`BytesIO` and safe in-memory helpers), and leave real stdlib modules untouched for internal imports.
- [ ] 5.2 Implement the user-namespace allowlist import gate (custom `__import__` and restricted `__builtins__`: remove `open`, `exec`, `eval`, `compile`, `input`, `breakpoint`, `help`, `exit`, `quit`), the global denied-module import hook (`pickle`, `shelve`, `pickletools`, `marshal`, `multiprocessing`, `ctypes`, `zipimport` globally; `subprocess` is allowed; full allowlist/denylist per Settled Contracts), and built-in C module classification so aliases like `posix` cannot bypass facades.
- [ ] 5.3 Install a `sys.addaudithook` that denies canonical-path reads matching `*.env`/`*.env.*` (resolve symlinks), denies thread creation (`_thread.start_new_thread`), and enforces the global denied-module import rule; allow child-process/subprocess launching (`os.system`, `os.exec*`, `os.fork`, `os.posix_spawn`, `os.spawn*`, `subprocess.Popen`) and network connects, and ensure stdlib internal startup still works.
- [ ] 5.4 Build the sanitized `os.environ` snapshot per the key-drop rule (`KEY`, `TOKEN`, `SECRET`, `PASSWORD`, `PASSWD`, `CREDENTIAL`, `AUTH`, `COOKIE`, `PRIVATE`, `CREDENTIALS_DIRECTORY`, `HOME`), make writes rejected/copy-only, and limit `getenv`/`putenv`/`unsetenv` to the copy; ensure no host environment mutation.
- [ ] 5.5 Enforce the timeout line-trace hook so user `sys.settrace(None)`-style escapes are prevented (audit/hook as needed) and catching `TimeoutError` cannot permanently evade timeout; ensure blocking C calls are documented as non-interruptible.

**Verification**
- [ ] 5.6 Add and run restriction tests covering: every allowlisted module imports (using pinned stdlib); denied modules raise clear `ImportError` both directly and via global hook; built-in module inventory test classifies all `sys.builtin_module_names`; `posix`/`_io`/`marshal` aliases blocked as required; `os` facade exposes process-launch/management functions and sanitized frozen/copy-only environ; `subprocess` imports and launches a harmless child process successfully; thread creation is denied even via `logging.threading` or other module attributes; canonical `*.env`/`*.env.*` reads denied including symlink-to-`.env`, writes allowed; network client modules import and loopback socket operations work (no external network in tests); `sys`/`io` facades expose only intended attributes; pickle-family and ctypes denied; timeout line trace cannot be removed; all tests deterministic and sandboxed in test temp dirs.
- [ ] 5.7 Run `bazel test //core/tools/python_eval:... --nocache_test_results` and `bazel test //tools/lint/starlark:no_comments --nocache_test_results`; confirm no live host service/files are touched and no host tools/network are used by actions.

**Review**
- [ ] 5.8 Review the policy table for consistency with Settled Contracts (no accidental deny of required modules, no accidental allow of denied built-ins/aliases), audit-hook coverage and bypasses, error clarity, comment-free Rust/Starlark, ownership/modes, and test coverage of edge/failure paths.

**Defect classification and logging**
- [ ] 5.9 Log defects as `D-5-NN` with regression tests; close all Critical/Major before Phase 6.

## Phase 6: Tool integration, docs, and final verification [PENDING]
**Phase prompt:** Act as the implementing agent for this phase only. Before editing, load the relevant skills with the `skill` tool: `code-philosophy`, `api-contracts-philosophy`, `testing-philosophy`, and `code-review`; follow their guidance. Implement the `Tool` integration and docs, run the full verification matrix, review, and log defects as `D-6-NN`.

**Files in scope:** `core/tools/python_eval/src/lib.rs` (and new tool module file if split), `core/tools/python_eval/README.md`, `core/tools/python_eval/BUILD.bazel`, tests under `core/tools/python_eval/`, this plan/defect log. No host binary or OpenCode files.

**Implementation**
- [ ] 6.1 Implement `PythonEvalTool` satisfying `core/framework::Tool`: `name()` returns `"python_eval"`; JSON schema parameters require string `version` and string `code`, with `version` declaring `"enum": ["3.15.2"]` and a description naming `3.15.2` as the only supported Python version (static model discovery from the tool definition), and `code` clearly described; description states supported version `3.15.2`, full module execution, JSON result envelope, default 5 s timeout/16 KiB caps, disabled thread creation, allowed child-process/subprocess launching with host-context inheritance, disabled pickle/ctypes, sanitized env, and the explicit soft-sandbox warning (in-process, same host fs/network/uid, child processes outside Python restrictions, not a security boundary).
- [ ] 6.2 Implement `Tool::execute` to parse arguments with framework helpers, validate version (plain error on mismatch/malformed naming supported version `3.15.2`), run through the worker, map results to `ToolResult::success`/`ToolResult::error`, and return `parallel_safe() == false`; expose `PythonEvalConfig` constructor (timeout/output caps only, no `stdlib_path`).
- [ ] 6.3 Add `core/tools/python_eval/README.md` covering purpose, settled contracts, self-contained embedded-runtime behavior (no external Python/stdlib files), module/operation policy, version discovery (schema `version` `enum` plus `sys.version_info` runtime discovery), security warnings, failure modes/timeouts, usage/config, build/test commands, provenance (`third_party/cpython` pin, libpython, stdlib archive), and explicit out-of-scope items.
- [ ] 6.4 Add integration tests through the `Tool` public interface: schema/name/description (including `version` schema `enum == ["3.15.2"]`), version validation naming supported version, execution/result JSON from the embedded stdlib archive with no external Python/stdlib files, caps/truncation, timeout/poison, restrictions, `parallel_safe == false`, malformed arguments, and no host-service/network side effects.

**Verification**
- [ ] 6.5 Run `bazel test //core/tools/python_eval/... --nocache_test_results --test_output=errors`, `bazel build //core/tools/python_eval:python_eval //third_party/cpython:libpython //third_party/cpython:python_headers //third_party/cpython:stdlib_archive`, and `bazel test //tools/lint/starlark:no_comments --nocache_test_results`.
- [ ] 6.6 Run the canonical gates: `bazel build //...`, `bazel test //third_party/... //core/... //tools/... //deploy/... //plugins/...`, and `bazel run //tools:verify`; record any pre-existing non-tool failures with evidence.
- [ ] 6.7 Confirm repository conventions: no comments in Starlark/Rust source, no `WORKSPACE`, no host shims/tools in fetch/build paths, new files/dirs owned `999:992` with modes `0660`/`0770`, and no implementation of out-of-scope items.

**Review**
- [ ] 6.8 Perform final code review across correctness, security, performance, and style/maintainability layers; verify the public contract against Settled Contracts, update README/plan notes, and confirm defects are closed or explicitly deferred.

**Defect classification and logging**
- [ ] 6.9 Log final-phase defects as `D-6-NN` in the defect log; mark the plan `status: complete` only when all Critical/Major defects are closed and verification passes (or pre-existing failures are explicitly documented).

## Out of Scope and Unresolved
- Out of scope: executing the implementation in this planning session; OpenCode/TypeScript plugin or sidecar bridge; host binary registration/wiring (no production harness binary in this checkout); multi-version Python dispatch; pip/site-packages/network package installation; process/OS-level isolation, cgroups, seccomp, or privilege dropping; pickle/shelve/marshal support; threading/multiprocessing support (child-process/subprocess launching is in scope); credential-file path denials beyond `*.env`/`*.env.*`; denial of network access; host environment mutation; dynamic `.so` loading.
- Unresolved/risks: whether the pinned `lto+static-full` `libpython3.15.a` bitcode links directly with rustc 1.92’s LLVM (Phase 2 smoke test decides; fallback order above); exact linker system flags required for static musl libpython (discovered by smoke test); whether `/proc/self/fd/<fd>` memfd zipimport works reliably with isolated `PyConfig` (Phase 4 test decides; fallback in-memory importer/frozen modules); behavior of allowed modules whose lazy imports touch globally denied modules (documented degraded edge cases); soft-sandbox bypasses through object traversal/C-level state are accepted and must be documented, not treated as fixed.

## Notes
- 2026-12-21: Plan created from the grilling design session (Q1–Q42); no implementation performed yet. Phase 1 gate evidence must be recorded here before Phase 2 begins.
- 2026-12-21: Added self-contained embedded-stdlib requirement (hermetic `stdlib_archive`, memfd in-memory loading, no external Python/stdlib files) and split the work into six phases (Phase 3 = embedded stdlib archive); prompt stages renumbered 01–06.

- 2026-12-21: Updated subprocess decision: child-process/subprocess launching is now allowed (`subprocess` module plus `os` process-launch/management functions); thread creation, threading/multiprocessing, pickle-family/ctypes, and global denied-module rules remain; subprocesses inherit host context and are documented as outside the Python restriction layer.
- 2026-12-21: User chose option 1 for the OpenCode prerequisite gate: accept the active prebuilt v2.6.6 stable-password rollout as satisfying Phase 1; source-auth materials are historical/superseded. Rewrote Stage 01 prompt and unblocked the plan to `status: in-progress, phase: 2`.
