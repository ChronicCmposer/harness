# python_eval

`python_eval` is a compile-time `core/framework::Tool` plugin at
`//core/tools/python_eval:python_eval` that evaluates model-authored Python
translation units in an embedded static `libpython` worker for the CPython
version pinned in `third_party/cpython/pin.json`. It exposes a
narrow tool contract (`name`, `description`, `parameters`, `execute`,
`parallel_safe`) and returns a deterministic JSON result envelope.

## Public API

The crate exports:

- `PythonEvalTool` — implements `framework::Tool` with tool name `python_eval`.
  Construct it with `PythonEvalTool::new(PythonEvalConfig)`; construction can
  fail with `PythonEvalError`. `parallel_safe()` is always `false` because all
  calls are serialized through one worker thread.
- `PythonEvalConfig` — `{ timeout: Duration, output_cap_bytes: usize,
  stdout_truncation_bytes: usize }`, with defaults of 5 seconds, 16 KiB
  (`16 * 1024` bytes), and 256 bytes. `PythonEvalConfig::new(timeout,
  output_cap_bytes)` defaults `stdout_truncation_bytes` to 256 and
  `with_stdout_truncation_bytes(usize)` overrides it. There is no `stdlib_path`
  or other runtime path option. Zero `timeout`, zero `output_cap_bytes`, or
  zero `stdout_truncation_bytes` is rejected at construction with a clear
  error.
- `PythonEval` — the underlying execution handle used by the tool; it exposes
  the same `execute(version, code)` entry point,
  `execute_cancellable(version, code, &CancellationToken)`, `config()`,
  `parallel_safe()`, and `is_poisoned()`. It is `Send + Sync` and serializes
  calls internally.
- `SUPPORTED_VERSION` — the pinned CPython version string from
  `third_party/cpython/pin.json`.
- `PythonEvalError` — construction/configuration error with `message()`.

`PythonEvalTool::execute` parses arguments with the framework helpers
(`require_object`, `malformed_arguments`) and validates that `version` is the
exact string `SUPPORTED_VERSION`, `code` is a string, and no unknown properties
are present (matching the schema's `additionalProperties: false`). Validation
failures are plain `ToolResult::error("python_eval: ...")` text with
`is_error = true` and no JSON envelope; a missing `version` reports
`python_eval: missing required argument 'version'. Arguments must include both
'version' and 'code', for example {"version":"<supported-version>","code":"<python source>"}.`,
a present but non-string `version` reports
`python_eval: 'version' must be the string "<supported-version>". Include both
required arguments, for example {"version":"<supported-version>","code":"<python source>"}.`,
and a string `version` other than `SUPPORTED_VERSION` reports
`python_eval: unsupported Python version '<value>'; supported version is
<supported-version>`. `PythonEvalTool::execute_cancellable` applies the same
validation and observes the framework `CancellationToken` before and during
execution.

### Tool schema

`parameters()` returns a JSON object schema with required string properties
`version` and `code`:

```json
{
  "type": "object",
  "properties": {
    "version": {
      "type": "string",
      "enum": ["<supported-version>"],
      "description": "Python interpreter version to use; <supported-version> is the only supported version. This argument is required alongside code."
    },
    "code": {
      "type": "string",
      "description": "Python module source for <supported-version> to execute in a fresh namespace; top-level statements, imports, and definitions run, and the repr of a trailing top-level expression is returned as result."
    }
  },
  "required": ["version", "code"],
  "additionalProperties": false
}
```

### Version discovery

Models discover the interpreter version in two ways:

1. Statically from the tool definition: the `version` property declares
   `"enum": ["<supported-version>"]` and a description naming the supported
   version as the only accepted value, and the tool description names it too.
   `<supported-version>` is the pinned CPython version from
   `third_party/cpython/pin.json`.
2. At runtime inside evaluated code: the synthetic `sys` facade exposes
   `sys.version` and `sys.version_info`, including the pinned version tuple,
   and `sys.platform`.

There is no multi-version dispatch; any other `version` value returns a plain
validation error naming the supported version.

## Result and error contract

Successful and execution-failure results are a JSON string in
`ToolResult.content` with these fields:

```json
{
  "ok": true,
  "result": "13",
  "stdout": "out\n",
  "stderr": "",
  "exception": null,
  "truncated": {"stdout": false, "stderr": false},
  "timed_out": false,
  "cancelled": false
}
```

- `ok` is `true` only when there was no compile/runtime exception, the call
  did not time out, and the call was not cancelled.
- `result` is the `repr` of a trailing top-level `ast.Expr` value, capped; it
  is `null` when there is no trailing expression and `"None"` when the value is
  `None`.
- `stdout` and `stderr` capture text written during execution.
- `exception` is `null` or `{"type", "message", "traceback"}`. Traceback
  formatting removes evaluator harness/policy frames and leading internal
  frames, leaving user frames under `<python_eval>`.
- `truncated` reports whether each stream exceeded the configured byte cap.
  Caps apply UTF-8-safe head+tail elision consistent with
  `core/framework/src/history.rs`; `result` uses the same cap. When `stdout` is
  longer than the configured `stdout_truncation_bytes` limit (default 256
  bytes), the full stdout is written to a mode-0600 temp file with an absolute
  path, the `stdout` field is replaced by the first configured number of bytes
  followed by a truncation notice naming that path, and `truncated.stdout` is
  `true`.
- `timed_out` is `true` when the execution timeout fired.
- `cancelled` is `true` when execution observed a cancellation request.
- `ToolResult.is_error` is `true` on compile errors, runtime exceptions,
  timeouts, cancels, blocked imports, and worker/poison errors.

Execution errors that occur in Python return the JSON envelope with
`is_error = true`. Worker-level failures (timeout without acknowledgement,
poisoned worker, worker shutdown) return plain `ToolResult::error("python_eval:
...")` text without the JSON envelope.

## Self-contained embedded runtime

The crate statically links the pinned `libpython` archive and embeds the
pruned Python standard library at compile time. The linked binary has no runtime dependency
on an external Python interpreter or CPython stdlib files:

- No `stdlib_path` option, no `PYTHONHOME`/environment search, no runfiles or
  filesystem stdlib lookup, and no temporary extraction.
- `//third_party/cpython:stdlib_archive` packages the required pruned stdlib
  tree as a deterministic zip. `core/tools/python_eval` embeds the zip bytes
  via Bazel `compile_data` and `include_bytes!`.
- The worker creates a Linux `memfd` containing the embedded zip and initializes
  an isolated CPython configuration (`isolated = 1`, `use_environment = 0`,
  `site_import = 0`, `write_bytecode = 0`, `parse_argv = 0`,
  `install_signal_handlers = 0`, `user_site_directory = 0`,
  `module_search_paths = ["/proc/self/fd/<fd>"]`). The interpreter stays in
  memory; the memfd is closed on worker shutdown.
- The interpreter version is checked at startup against `SUPPORTED_VERSION`.

Explicit model-code filesystem access remains allowed by policy and is
distinct from the binary's own runtime dependencies. The tool starts and runs
correctly from an empty working directory with `PYTHON*` environment variables
cleared and no external Python/stdlib installation.

## Python module and operation policy

The restriction layer is implemented in `src/policy.py` with declarative
synthetic-module decorators (`keep`/`drop`/`replace`/`wrap`), a per-call
restricted `__builtins__` with a custom `__import__`, a global meta-path import
guard, and a `sys.addaudithook`. Real stdlib modules remain untouched for
internal CPython and module internals; the policy shapes the model-visible
surface.

User-visible imports are an explicit allowlist; every other module raises a
clear `ImportError` naming the blocked module.

- Pure compute/data and general utility modules: `math`, `cmath`, `statistics`,
  `decimal`, `fractions`, `random`, `itertools`, `functools`, `operator`,
  `collections` (`collections.abc`), `heapq`, `bisect`, `array`, `copy`,
  `copyreg`, `json`, `re`, `string`, `stringprep`, `textwrap`, `difflib`,
  `unicodedata`, `base64`, `binascii`, `hashlib`, `hmac`, `struct`, `codecs`,
  `csv`, `datetime`, `calendar`, `enum`, `dataclasses`, `typing`, `abc`,
  `numbers`, `pprint`, `traceback`, `warnings`, `contextlib`, `contextvars`,
  `types`, `weakref`, `keyword`, `ast`, `token`, `opcode`, `dis`, `graphlib`,
  `reprlib`, `quopri`, `ipaddress`, `shlex`, `configparser`, `html`,
  `html.parser`, `html.entities`, `xml.etree.ElementTree`, `argparse`,
  `__future__`, `colorsys`, `annotationlib`, `tomllib`, `getopt`, `optparse`,
  `symtable`, `this`, `__hello__`, `secrets`, `uuid`, `logging`, `unittest`,
  `doctest`, `time`, `fnmatch`.
- Filesystem/OS modules (with an `os` facade): `os`, `posixpath`, `ntpath`,
  `genericpath`, `pathlib`, `shutil`, `tempfile`, `glob`, `fileinput`,
  `linecache`, `tokenize`, `mmap`, `filecmp`, `sysconfig`, `platform`,
  `locale`, `gettext`, `mimetypes`, `stat`, `inspect`, `zoneinfo`.
- Network/client modules: `socket`, `ssl`, `http` client modules (`http.server`
  denied), `urllib` (`error`, `parse`, `request`, `response`, `robotparser`),
  `ftplib`, `imaplib`, `smtplib`, `poplib`, `email`, `xmlrpc.client`.
- Compression/database/archive modules: `dbm`, `sqlite3`, `zipfile`, `tarfile`,
  `gzip`, `bz2`, `lzma`, `zipapp`, `wave`, `plistlib`, `mailbox`.
- Child processes: `subprocess` (and the `os` process-launch/management
  functions) is allowed. See the security warning below.
- Synthetic facades: `os` keeps process-launch and management functions
  (`system`, `popen`, `exec*`, `spawn*`, `fork*`, `kill*`) and drops `_exit`,
  `abort`, `sys`, `environb`, `getenvb`, and `reload_environ`; `importlib`
  exposes `import_module(name, package=None)` and the full `importlib.util`
  submodule. `sys` and `io` expose the full real modules, including
  `sys.stdin`/`sys.stdout`/`sys.stderr`, `sys.path`, `sys.modules`, `io.open`,
  `io.open_code`, and the `io` file/stream classes.
- `importlib` facade: `import_module` applies the same per-session
  allowlist/denylist as `__import__` before delegating, rejects relative names,
  and returns session facades for `os` and `importlib`. The full `importlib.util`
  submodule is exposed via `import importlib.util`, `from importlib import util`,
  and `importlib.import_module("importlib.util")`. Other submodules
  (`importlib.machinery`, `importlib.abc`, etc.), `reload`, and the rest of the
  real `importlib` module remain blocked by policy. `importlib.util` includes
  loader APIs (`spec_from_file_location`, etc.) that can load and execute
  arbitrary host `.py` files, bypassing the import gate and remaining
  restrictions; this is a documented soft-sandbox risk rather than a security
  boundary.

Denied modules include `threading`, `_threading_local`, `multiprocessing`,
`concurrent`, `asyncio`, `selectors`, `socketserver`, `queue`, `sched`,
`signal`, `resource`, `pty`, `tty`, `curses`, `termios`, `fcntl`, `timeit`,
`trace`, `tracemalloc`, `cProfile`, `profile`, `pstats`, `codeop`, `code`,
`bdb`, `pdb`, `cmd`, `_pyrepl`, `turtle`, `antigravity`, `getpass`,
`__phello__`, import machinery and packaging helpers (`zipimport`, `pkgutil`,
`modulefinder`, `runpy`, `site`, `venv`, `ensurepip`, `pydoc`, `rlcompleter`,
`py_compile`, `compileall`, `tabnanny`), serialization and FFI (`pickle`,
`shelve`, `pickletools`, `marshal`, `ctypes`), and server modules (`netrc`,
`webbrowser`, `wsgiref`, `xmlrpc.server`, `http.server`).
Globally denied imports are enforced by the meta-path guard, builtins import
wrapper, and audit hook: `pickle`, `shelve`, `pickletools`, `marshal`,
`multiprocessing`, `ctypes`, `zipimport`, plus aliases `_pickle`, `_ctypes`,
`_multiprocessing`. Built-in C modules not explicitly allowed are denied by
name; aliases such as `posix`, `_io`, `_thread`, and `marshal` cannot bypass
the facades. `xml` is allowed only as `xml.etree.ElementTree`.

Removed from the per-call builtins: `exit`, `quit`. The builtins `open`,
`exec`, `eval`, `compile`, `input`, `breakpoint`, and `help` are available;
built-in `open`, the full `io` module, and the full `sys` module expose ordinary
Python file/stream read and write operations (file-object `.read()`/`.write()`,
`sys.stdin`/`sys.stdout`/`sys.stderr`), subject to the audit-hook restrictions
below.

Operation-specific rules enforced by the audit hook and facades:

- Canonical-path reads of files matching `*.env` or `*.env.*` are denied
  (including symlinks and full-path matches); writes to those and all other
  paths remain allowed. Credential locations such as `/root/.ssh/**`,
  `**/.netrc`, and `/etc/opencode/credentials/**` are **not** denied by policy.
- Thread creation events (`_thread.start_new_thread`,
  `_thread.start_joinable_thread`) are denied globally, including through
  module attributes such as `logging.threading`.
- `sys.settrace` and `sys.monitoring.register_callback` are denied by the audit
  hook.
- Child-process and subprocess launching (`os.system`, `os.exec*`, `os.fork`,
  `os.posix_spawn`, `os.spawn*`, `subprocess.Popen`) is allowed.
- Network connects remain allowed, and other filesystem reads/writes remain
  allowed.
- `os.environ` is a per-call sanitized copy dropping keys containing `KEY`,
  `TOKEN`, `SECRET`, `PASSWORD`, `PASSWD`, `CREDENTIAL`, `AUTH`, `COOKIE`,
  `PRIVATE`, plus `HOME` and `CREDENTIALS_DIRECTORY`. Writes are copy-only;
  `getenv`/`putenv`/`unsetenv` operate on the copy and never mutate the host
  environment.

## Security warning: soft sandbox, not a security boundary

This tool does **not** provide process or OS isolation. Model code runs
in-process inside the host process, on the same host uid, filesystem, and
network. The restriction layer reduces accidental capabilities but is
bypassable, for example through object traversal that reaches real modules
exposed as attributes of allowed modules (`logging.sys`, `logging.threading`),
which can bypass facades and disable the timeout monitor, frame or interpreter
state manipulation, or C-level side effects. Built-in `open`, `exec`, `eval`,
`compile`, the full `sys`/`io` modules, and `importlib.util` loader APIs are
also exposed, so Python-level restrictions are not a security boundary. Do not
treat Python-level restrictions as a security boundary.

Additional consequences of in-process embedding:

- A CPython crash or `abort` kills the host process.
- Blocking C calls (including `time.sleep` and long native operations) cannot
  be interrupted by the Python timeout hook.
- The worker is a single Rust thread that cannot be forcibly killed; a hung
  call poisons the worker rather than being aborted.
- Child processes launched through `subprocess` or `os` inherit the host uid,
  filesystem, network, and environment (including variables hidden from the
  sanitized `os.environ` copy) and are outside the Python restriction layer.
- Filesystem access is full host read/write except the `*.env`/`*.env.*` read
  denial; network access is not denied.

## Failure modes, timeouts, and poisoning

- Default execution timeout is 5 seconds, configurable via
  `PythonEvalConfig::timeout`. Enforcement uses a `sys.monitoring` LINE
  callback raising `TimeoutError`; on the public facade `sys.settrace(None)`
  and `sys.monitoring.register_callback` are denied by the audit hook, and
  catching `TimeoutError` in a loop does not evade the timeout. As noted in
  the security warning, object-traversal bypasses can still reach the real
  monitoring API. Blocking C calls may still outlive the timeout.
- When the timeout fires and the worker acknowledges within a 250 ms grace
  window, the call returns the JSON envelope with `timed_out = true`,
  `exception.type = "TimeoutError"`, `ok = false`, and `is_error = true`, and
  the worker remains usable.
- If the worker does not acknowledge within the grace window, the worker is
  poisoned. Later calls return a plain `ToolResult::error` mentioning
  `poisoned` until a new `PythonEvalTool` is constructed.
- Cooperative cancellation uses the framework `CancellationToken` checked
  through the same `sys.monitoring` LINE callback via a shared atomic flag
  exposed through the embedded-runtime FFI bridge. A pre-cancelled call
  returns immediately without executing code. Cancellation during a running
  loop raises `CancelledError`, returns the JSON envelope with
  `cancelled = true`, `ok = false`, `timed_out = false`,
  `exception.type = "CancelledError"`, and leaves the worker usable; catching
  broad exceptions does not prevent cancellation. Blocking C calls may still
  outlive the cancellation request until they return or the timeout path
  poisons the worker, matching the timeout behavior.
- `PythonEval::is_poisoned()` / `PythonEvalTool::is_poisoned()` reports worker
  state.
- Dropping the tool sends a shutdown request, joins the worker thread, releases
  interpreter state, calls best-effort `Py_FinalizeEx`, and closes the stdlib
  memfd.

## Build and test

```sh
bazel build //core/tools/python_eval:python_eval
bazel test //core/tools/python_eval/... --nocache_test_results --test_output=errors
bazel test //tools/lint/starlark:no_comments --nocache_test_results
```

These test modules are compiled into the single
`//core/tools/python_eval:python_eval_suite_test` binary (run serially with
`--test-threads=1`):

- `basic_semantics_test` — result envelope, stdout/stderr, trailing-expression
  `repr`, traceback stripping, caps/truncation.
- `self_contained_test` — execution from the embedded stdlib in an empty
  directory with `PYTHON*` cleared and no external stdlib path.
- `serialized_shutdown_test` — serialized concurrent calls, memfd/thread
  cleanup on drop.
- `timeout_poison_test` — timeout envelope, recovery, poison behavior.
- `restrictions_test` — allowlisted imports, denied modules/aliases/global
  hook, built-in inventory, facades, sanitized environment, thread denial,
  subprocess launch, `*.env` read denial/writes, loopback socket/`ssl`, XML-only
  `ElementTree`, `os.path`.
- `restriction_timeout_test` — timeout hardenings and recovery.
- `tool_test` — public `Tool` contract: name/schema/description, config
  validation, argument/version validation, execution envelope, restrictions and
  subprocess launch, timeout/poison, `ToolRegistry` integration, and cooperative
  cancellation (pre-cancelled calls, cancellation during loops and
  broad-exception handlers, prompt return, worker usability, unchanged
  timeout/normal behavior).
- `tool_self_contained_test` — embedded-stdlib execution through the public
  `Tool` interface with no external Python files and no temp-directory files.

## Provenance

- CPython is pinned in `third_party/cpython/pin.json` (version, release, and
  `astral-sh/python-build-standalone` archive layout) with archive, binary,
  and stripped-binary SHA-256 pins.
- `//third_party/cpython:libpython` and `//third_party/cpython:python_headers`
  expose the pinned static archive, its build-tree link dependencies, and the
  pinned versioned `include/python3.<minor>` headers for direct C-API FFI
  without PyO3 or bindgen.
- `//third_party/cpython:stdlib_archive` is the deterministic hermetic zip of
  the retained stdlib sources, built by the in-repo Go tool
  `//tools/stdlib_archive:stdlib_archive` (no host zip/tar/python/shell tools)
  and embedded in this crate at compile time.
- See `third_party/cpython/README.md` for pin, pruning, archive, and linking
  details.

## Out of scope and unresolved

Out of scope in this plan:

- OpenCode/TypeScript plugin or sidecar bridge; host binary registration or
  production harness wiring.
- Multi-version Python dispatch; `pip`/`site-packages`/network package
  installation.
- Process/OS-level isolation, cgroups, seccomp, or privilege dropping;
  dynamic `.so` loading.
- `pickle`/`shelve`/`marshal` support and `threading`/`multiprocessing`
  support (child-process/subprocess launching is in scope).
- Credential-file path denials beyond `*.env`/`*.env.*`; denial of network
  access; host environment mutation.

Unresolved/accepted risks:

- Soft-sandbox bypasses through object traversal and C-level state are accepted
  and documented above rather than fixed.
- Allowed modules whose lazy imports touch globally denied modules may degrade
  at that import edge; the restriction layer reports the blocked import.
- Blocking C calls can outlive the Python timeout; the worker can be poisoned
  until the tool is recreated.
