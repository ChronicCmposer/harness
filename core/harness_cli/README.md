# harness-cli

`//core/harness_cli:harness_cli` is a standalone terminal REPL that connects
`//core/framework:framework` to an OpenAI-compatible streaming
`/chat/completions` endpoint. It exposes exactly two tools (`python_eval` and
the shared framework `build_info` tool), loads an XDG JSON config with
interactive bootstrap, renders StreamServer-style themed sections and stats
with the shared
`//core/framework:framework_session` theme, renderer, stats, input, key
decoding, raw-mode editor, shutdown/signal, redaction, and shared session runtime modules,
and provides a raw-mode multiline Vim-style editor on a TTY.

## Config file

### Location and bootstrap

- Default path: `$XDG_CONFIG_HOME/harness/config.json` when
  `XDG_CONFIG_HOME` is non-empty, otherwise `$HOME/.config/harness/config.json`.
- `--config <path>` overrides the default path.
- If the config file does not exist, the CLI bootstraps it interactively on
  stderr:

  ```text
  apiToken (optional):
  baseUrl:
  ```

  The token prompt disables echo on a TTY and may be left empty. Both values
  are validated before anything is written. A successful bootstrap creates
  parent directories and atomically writes the full defaulted config with
  permissions `0600`. Validation failures and non-`NotFound` read errors leave
  the filesystem untouched and exit `1`.
- If `XDG_CONFIG_HOME` and `HOME` are both unset, config-path resolution fails
  with exit `1`.
- The common schema, defaults, validation helpers, XDG/HOME path resolution,
  bootstrap prompts, and atomic `0600` write come from the shared
  `framework_core::config_file` module. `harness_cli` keeps its `harness`
  application directory, its full 17-field schema with the shared common fields
  (including the five color settings) plus its three `python*` host
  extensions, and its existing piped-stdin bootstrap behavior; the shared
  TTY-only bootstrap entry point rejects a missing config when stdin is not a
  terminal without writing.
- After config load or bootstrap succeeds, the CLI resolves the loaded file's
  canonical absolute path (relative `--config` paths are resolved against the
  working directory; `.`/`..` components and symlinks are resolved). The
  shared `build_info` tool returns this path as `configPath`; config contents
  and tokens are never included.

### Schema and defaults

The file is a JSON object with camelCase keys. `baseUrl` is the only required
field; unknown fields and invalid types are rejected. The shared `config_file`
common schema covers `apiToken`, `baseUrl`, `model`, `systemPrompt`,
`contextWindowTokens`, `reservedOutputTokens`, `safetyMarginTokens`,
`maxToolOutputBytes`, `maxToolRounds`, `textColor`, `thinkingTextColor`,
`toolCallColor`, `agentResponseColor`, and `notificationColor`. The three
`python*` fields are the `harness_cli` host extension allowlist. Color values
are case-insensitive `#RRGGBB` hex and reject invalid input with the field name;
their defaults are `#ffffff`, `#b0b0b0`, `#ffffff`, `#ffffff`, and `#ffffff`.

| Field | Type | Default | Constraints |
| --- | --- | --- | --- |
| `apiToken` | string | `""` | Empty omits the `Authorization` header; non-empty must not contain whitespace or control characters |
| `baseUrl` | string | required | Absolute `http://` or `https://` URL with a host, optional valid port, no userinfo, no whitespace/control characters |
| `model` | string | `minicpm5-2b` | Bare wire model id; no provider prefix (`/`), whitespace, or control characters |
| `systemPrompt` | string | `""` | Sent as the system message when non-empty |
| `contextWindowTokens` | integer | `131072` | Prompt budget plus reserved output and safety margin |
| `reservedOutputTokens` | integer | `8192` | Must keep `contextWindowTokens > reservedOutputTokens + safetyMarginTokens` |
| `safetyMarginTokens` | integer | `64` | Greater than zero |
| `maxToolOutputBytes` | integer | `16384` | Greater than zero; framework tool-output cap |
| `maxToolRounds` | integer | `16` | Greater than zero |
| `pythonTimeoutSeconds` | integer | `5` | Greater than zero |
| `pythonOutputCapBytes` | integer | `16384` | Greater than zero; `python_eval` stdout/stderr/result cap |
| `pythonStdoutTruncationBytes` | integer | `256` | Greater than zero; `python_eval` stdout spill/truncation limit |
| `textColor` | string | `#ffffff` | Case-insensitive `#RRGGBB`; used for prompt, text, tool results, errors, and stats |
| `thinkingTextColor` | string | `#b0b0b0` | Case-insensitive `#RRGGBB`; reasoning deltas |
| `toolCallColor` | string | `#ffffff` | Case-insensitive `#RRGGBB`; compact `[tool] args` lines |
| `agentResponseColor` | string | `#ffffff` | Case-insensitive `#RRGGBB`; streamed assistant response text |
| `notificationColor` | string | `#ffffff` | Case-insensitive `#RRGGBB`; notification banner and frame blocks |

A minimal config is:

```json
{"baseUrl":"http://llama.cpp:3000/v1"}
```

There is no startup network preflight; the first HTTP request happens only
after the first non-blank user turn. Each agent session generates one random
`ses_<32 hex>` identifier in the framework and sends it as `x-opencode-session`
on every model request so OpenCode Go/Console can route and cache the
conversation.

### Empty-token behavior

`/core/framework:framework` accepts an empty `apiToken`. When the token is
empty, requests omit the `Authorization` header entirely; non-empty tokens are
sent as `Authorization: Bearer <token>`. Tokens are redacted from config debug
output and framework error/body excerpts.

## Command-line interface

```text
usage: harness-cli [--help | --version | --config <path>]
```

- `--help` prints usage and options to stdout and exits `0`.
- `--version` prints `harness-cli <version> (<commit>)` to stdout and exits `0`.
  Default unstamped builds use `0.0.0` and a 40-zero commit; release builds use
  Bazel stable status provenance.
- `--config <path>` selects a config file path.
- No arguments starts a session using the default XDG/HOME config path.
- Unknown arguments, missing/flag-like/empty `--config` values, and extra
  arguments print an error plus usage to stderr and exit `2`.

## Theme and terminal behavior

- Theme construction, `#RRGGBB` color parsing, xterm-256 quantization, ANSI/plain
  section rendering, tool-call/result lines, and stats formatting come from the
  shared `//core/framework:framework_session` crate (`theme`, `render`, `stats`,
  `input`, `keys`, `editor`, `signal`, `redaction`, `session`).
  This host maps its validated config to the shared `CommonConfig` through
  `Config::common_config` and calls `framework_session::session::run_session`
  (or `run_session_process_io` for the binary); the shared runtime builds the
  theme from `CommonConfig` with `Theme::from_config`. The shared runtime
  redacts the model `apiToken` and any host-supplied secrets from displayed
  text, reasoning, tools, stats, notices, errors, and optional observer tee
  payloads.
- Colors are `#RRGGBB` and are quantized to the nearest xterm-256 color.
- ANSI color output is emitted only when stdout is a TTY. Non-TTY stdout is
  plain text so piped/logged transcripts stay clean.
- When stdout is a TTY, startup requires a 256-color-capable terminal. The
  CLI recognizes common `TERM` values (for example `xterm-256color`, `screen`,
  `tmux`, `kitty`, `alacritty`) and otherwise probes `tput colors >= 256`;
  unsupported terminals fail startup on stderr with exit `1`.
- The prompt, thinking, assistant response, tool call/result, and stats
  sections use the theme roles above. Sections are separated by blank lines,
  tool results are indented by two spaces, thinking and response stream as
  deltas, and output flushes immediately.

## REPL behavior

### REPL commands

- Typed lines are checked before blank-line handling and before any model
  turn. Matching is exact and case-sensitive against the trimmed line.
- `/exit` and `/quit` end the session gracefully: the session summary prints
  and the process exits `0`, including zero-turn sessions. They work for both
  TTY and piped/non-TTY stdin.
- `/clear` invokes `LineInput::clear_screen()` and returns to the prompt. On a
  TTY this clears the screen and redraws the prompt; on non-TTY input it is a
  no-op and emits no ANSI sequences. It records no turn, stats, or history.
- Any other input, including other slash-prefixed text such as `/help`,
  `/exit now`, or `/clear extra`, is not intercepted and reaches the model
  unchanged.

### Input modes

- **TTY stdin**: the raw-mode multiline editor is used. It enables the kitty
  keyboard protocol push/pop and bracketed paste on entry/exit, restores the
  saved termios state and protocol sequences on every exit path (including
  errors and forced shutdown), and redraws width-aware using `TIOCGWINSZ` with
  an 80-column fallback. The active prompt is `[I]> ` (Insert), `[N]> `
  (Normal), or `[V]> ` (Visual) in the prompt/text theme color; wrapped and
  multiline continuation rows use two leading spaces.
- **Non-TTY stdin**: each line is one submitted turn (LF and CRLF line endings
  are stripped; bare CR is preserved); EOF exits gracefully with the summary.
  The `LineInput::clear_screen` host hook is a no-op for non-TTY inputs, so
  piped or logged output stays free of ANSI clear sequences (including the
  `/clear` REPL command).
- Blank or whitespace-only buffers are ignored and never sent to the endpoint.
  Submitted content is sent verbatim with internal newlines and no trailing
  newline.
- History is in-memory for the process and shared across prompts; it is not
  persisted to disk.

### Multiline and Insert mode

- Plain `Enter` submits; `Shift+Enter` (`CSI 13;2u`, `CSI 27;2;13~`, `ESC CR`)
  and `Ctrl+J` insert a newline and stay in Insert.
- Bracketed paste inserts literal multiline text (CRLF/CR normalized to LF)
  without submitting.
- Editing keys: UTF-8 text insertion, `Left`/`Right`, `Up`/`Down`,
  `Home`/`End`, `Ctrl+A`/`Ctrl+E` (home/end), `Backspace`, `Delete`.
- `Ctrl+L` clears the screen (`\x1b[2J\x1b[H`), resets redraw tracking, and
  redraws the current prompt. It works in Insert, Normal, Visual, Search, and
  pending command states without changing text, cursor, mode, undo history, or
  pending input. `Editor` implements `LineInput::clear_screen` with the same
  behavior for host reuse.
- `Up` on the first logical line and `Down` on the last logical line navigate
  submission history; `Ctrl+P`/`Ctrl+N` navigate history at any position.
- `Escape` finishes the insert session and enters Normal mode.
- `Ctrl+C` is a deterministic two-step interrupt: the first press cancels the
  current input line (clearing the buffer and returning to a fresh Insert
  prompt from any mode) and prints one stderr notice while keeping the session
  alive; a consecutive `Ctrl+C` with no intervening key, submission, or
  completed turn exits gracefully with the session summary. Any other key, a
  submission, or a completed turn resets the armed state. `Ctrl+D` on an empty
  buffer exits gracefully, otherwise it deletes forward.

### Normal mode

- Motions with optional counts: `h j k l w W b B e E 0 ^ $ gg G`.
- Operators with motions, counts, and doubled forms: `d`, `c`, `y` (for
  example `dw`, `d2w`, `dd`, `cc`, `yy`).
- Single-command edits: `x X D C s S r<char> J p P`.
- Enter Insert: `i` (before), `I` (first non-blank), `a` (after), `A` (line
  end), `o`/`O` (open line below/above).
- Undo/redo: `u` and `Ctrl+R`, with counts. Snapshots are taken per normal
  command and per insert session.
- One unnamed register backs `d`/`c`/`y`/`x`/`X`/`D`/`C`/`s`/`S` and `p`/`P`.
- `Enter` submits from Normal mode; `Shift+Enter`/`Ctrl+J` insert a newline.
- `Ctrl+C` follows the same two-step interrupt/cancel semantics as Insert mode;
  `Ctrl+D` on an empty buffer exits gracefully, otherwise deletes under the
  cursor.
- `Up`/`Down` at the first/last logical line navigate history; elsewhere they
  move lines. `Ctrl+P`/`Ctrl+N` always navigate history.

### Visual mode and search

- `v` starts characterwise Visual selection; `V` starts linewise Visual
  selection. Blockwise selection is not supported (`Ctrl+V` is ignored as an
  unknown key). Selection is rendered with reverse video (`\x1b[7m` on ANSI
  TTY output).
- Visual motions accept counts; `o` swaps the selection anchor and cursor.
- Visual operators: `d`/`x` delete, `c` change, `y` yank, `p`/`P` replace the
  selection with the register, `r<char>` replace selected characters,
  `u`/`Ctrl+R` undo/redo, `Esc`/`v`/`V` exit.
- `/` searches forward and `?` searches backward for literal, case-sensitive
  substrings with wraparound. `Enter` confirms; an empty query repeats the last
  pattern; `n`/`N` repeat in the same/opposite direction; `Esc` cancels.
  A missing pattern prints `Pattern not found: <pattern>` to stderr and leaves
  the cursor unchanged.
- Search supports backspace/delete, left/right/home/end editing; pasted
  newlines are flattened to spaces. `Ctrl+C` cancels the current input line and
  follows the same two-step interrupt semantics as all other modes.

### Exit, stats, and errors

- Every non-blank submitted turn prints per-assistant-step stats and
  per-tool-step stats, plus a session summary on normal/graceful exit:

  ```text
  [stats] assistant step=1 0.01s in=12 cached=0 uncached=12 out=3 reasoning=0 total=15 finish=stop
  [stats] tool step=2 python_eval 0.00s ok
  [stats] context pruned omitted_turns=1 omitted_tokens=123
  [stats] summary wall=00:00:03 turns=1 assistant_steps=1 tool_calls=0 in=12 cached=0 uncached=12 out=3 reasoning=0 total=15
  [stats] tools python_eval x1 0.00s · build_info x1 0.00s
  ```

  Cost fields appear only when usage includes cost; `tools none` appears when
  no tool ran.
- Prompts, thinking, assistant responses, tool calls/results, and stats go to
  stdout. Bootstrap prompts, search not-found notices, startup/config failures,
  and per-turn REPL errors go to stderr.
- Tool failures (including malformed arguments and Python exceptions) are
  returned to the model as tool error results, rendered, and the turn
  continues. HTTP/protocol/context/turn errors print to stderr, roll history
  back for the failed turn, and keep the REPL alive.
- Prompt-level `Ctrl+C` is a deterministic two-step interrupt: the first press
  cancels the current input line (clearing the buffer and returning to a fresh
  Insert prompt from any mode), prints the stderr line
  `harness-cli: input cancelled (press Ctrl+C again to exit)`, and keeps the
  session alive. A consecutive `Ctrl+C` with no intervening key, submission, or
  completed turn exits gracefully: the session summary prints to stdout and the
  process exits `0`. Any other key, a submission, or a completed turn resets the
  armed state. EOF, `Ctrl+D` on an empty buffer, and the `/exit`/`/quit`
  commands exit gracefully with summary.
- `SIGINT`/`SIGTERM` use the shared `framework_session` signal shutdown: the
  first signal during a live session or turn emits one stderr line built from
  the `harness-cli` program label
  `harness-cli: shutting down gracefully (press Ctrl+C again to force exit)`,
  cancels the active turn's cancellation token, stops the REPL, prints the
  session summary to stdout, and exits `0`. A second signal during an active
  turn (including `Ctrl+C` while a turn is running, which delivers `SIGINT`)
  forces exit `130` with terminal state restored and no summary. Stalled
  streaming transport is aborted promptly by the curl multi poll loop while
  stdout section framing and terminal state remain intact.
- Config/bootstrap/startup/terminal-capability failures and stdout write
  failures exit `1`; CLI usage errors exit `2`.

## Registered tools

Exactly two tools are exposed to the model; the policy is allow-all and
`maxToolRounds` bounds tool-call rounds.

- `python_eval`: evaluates model-authored Python in the embedded CPython
  runtime pinned in `third_party/cpython/pin.json`. Arguments are
  `{"version":"<supported-version>","code":"..."}`; the accepted version is
  `SUPPORTED_VERSION` as documented in `core/tools/python_eval/README.md`. The
  timeout, output cap, and stdout truncation limit come from
  `pythonTimeoutSeconds`, `pythonOutputCapBytes`, and
  `pythonStdoutTruncationBytes`. Results and errors use the JSON envelope documented
  in `core/tools/python_eval/README.md`; `parallel_safe` is `false`.
- `build_info`: the shared `framework::build_info::BuildInfoTool` with
  description `Return build and configuration information for this harness.`,
  empty object parameters (`{"type":"object","properties":{}}`), non-object
  arguments returned as a tool error, and `parallel_safe` `true`. The host
  supplies its build-info input from `harness_cli_core::{VERSION, COMMIT}` and
  the resolved config path when present. It returns
  `{"version":"<version>","commit":"<commit>","configPath":"<absolute path>","libharness":{"version":"<libharness version>","commit":"<libharness commit>"}}`
  for sessions that loaded or bootstrapped a config file from disk, where
  `configPath` is the resolved absolute canonical filesystem path of that
  `config.json`. In-process callers that pass no config path to
  `harness_cli::host::run_host_session` receive
  `{"version":"<version>","commit":"<commit>","libharness":{"version":"<libharness version>","commit":"<libharness commit>"}}`
  with `configPath` omitted deterministically and no environment or filesystem
  path discovery.

The framework caps stored tool output at `maxToolOutputBytes` with UTF-8-safe
head+tail elision.

## Target layout and dependency boundaries

- `//core/harness_cli:harness_cli_core` contains the non-session modules
  (`cli`, `config`) and build provenance.
  It depends on `//core/framework:framework_core`,
  `//core/tools/python_eval:config`, `serde`, and `serde_json`; it does not
  link `python_eval`/libpython, `framework_session`, or the full framework
  transport/tokenizer.
- `//core/harness_cli:harness_cli_session` contains the thin host wrapper
  (`host::run_host_session`, `host::run_cli`): it maps `Config` to the shared
  `CommonConfig`, registers the host `python_eval` tool, passes the framework
  build-info input (`version`, `commit`, and the resolved config path when
  available) and the `harness-cli` program label, and calls the
  `framework_session` session runtime, which registers the shared `build_info`
  tool. It depends on `:harness_cli_core`,
  `//core/framework:framework`, `//core/framework:framework_session`, full
  `//core/tools/python_eval:python_eval`, and `serde_json`.
- `//core/harness_cli:harness_cli_lib` is the umbrella crate that re-exports the
  core modules, `framework_session`'s `editor`, `input`, `keys`, `redaction`,
  `render`, `signal`, `stats`, `theme`, and `session`,
  and the session-wired `run`/`run_main` facade;
  `//core/harness_cli:harness_cli` is the binary.

Test targets are classified by their dependency closure:

- **Light**: `cli_test` and `config_test` depend only on `:harness_cli_core`
  plus the direct lightweight crates their imports use (`framework_core`,
  `serde_json`). None has a path to `framework_session`, full `framework`,
  `curl_native`, OpenSSL, `python_eval`, `cpython_native`, or `libpython`.
  The moved theme, renderer, stats, input, key-decoder, editor, Vim, signal,
  redaction, and generic session tests are framework targets
  (`//core/framework:theme_test`, `//core/framework:render_test`,
  `//core/framework:stats_test`, `//core/framework:input_test`,
  `//core/framework:keys_test`, `//core/framework:editor_test`,
  `//core/framework:vim_test`, `//core/framework:signal_test`,
  `//core/framework:redaction_test`, and `//core/framework:session_test`);
  `framework_session` now links full `framework` for the native session
  runtime, so those targets have no libpython path but do reach full framework.
- **Host-heavy**: `session_test` covers host-specific behavior (Python and
  shared `build_info` output and description, config integration, `Config`
  validation, `harness-cli` program label, and the thin host wrapper) and links
  the umbrella crate, full framework, and real `python_eval`. Generic session
  behavior lives in `//core/framework:session_test` with mock tools and
  loopback SSE servers.
- **Black-box**: `e2e_test` spawns the `harness_cli` binary through
  `HARNESS_CLI_BIN` with `data = [":harness_cli"]` and depends only on
  `:harness_cli_core` and `serde_json`. The `:harness_cli` data edge is a
  runfile dependency, not a compile/link dependency.

Audit the boundaries with `bazel query`:

```sh
bazel query 'deps(//core/harness_cli:e2e_test, 1)'
bazel query 'deps(//core/harness_cli:harness_cli_core, 1)'
bazel query 'somepath(//core/harness_cli:cli_test, //core/framework:framework)'
bazel query 'somepath(//core/harness_cli:cli_test, //core/framework:curl_native)'
bazel query 'somepath(//core/harness_cli:cli_test, //third_party/cpython:libpython)'
for t in cli_test config_test; do
  bazel query "somepath(//core/harness_cli:$t, //core/framework:framework)"
  bazel query "somepath(//core/harness_cli:$t, //core/framework:curl_native)"
  bazel query "somepath(//core/harness_cli:$t, //third_party/cpython:libpython)"
done
```

The light-test `somepath` queries print `Empty results`; `session_test` and
the `harness_cli` binary retain paths to full framework, `curl_native`, and
`libpython`.

## Build, test, and run

```sh
bazel build //core/harness_cli:harness_cli
bazel test //core/harness_cli/... --nocache_test_results
bazel run //core/harness_cli:harness_cli -- --help
bazel run //core/harness_cli:harness_cli -- --version
bazel test //tools/lint/starlark:no_comments --nocache_test_results
bazel run //tools:verify
```

## Binary stripping and debug info

`//core/harness_cli:harness_cli` is built with `rustc_flags = ["-Cstrip=symbols"]`
by default, so the primary output is stripped of all symbols and debug
sections (no `.debug_*`, `.symtab`, or `.strtab`; about 37 MB instead of 77 MB
unstripped). `rustc` runs its strip pass after linking, so the stamped
`VERSION`/`COMMIT` strings embedded in `.rodata` and `--version` output are
unchanged. Every consumer of the label (including `e2e_test`'s
`HARNESS_CLI_BIN` runfile and any packaging that embeds the binary) therefore
receives the stripped artifact. No separate split-debug (`--only-keep-debug`)
artifact is produced; shipped binaries carry no debug symbols.

For local debugging, build an unstripped binary with full debug info:

```sh
bazel build -c dbg //core/harness_cli:harness_cli
```

The `:harness_cli_dbg` config setting omits `-Cstrip=symbols` in `dbg`
compilation mode while `-c fastbuild` and `-c opt` outputs remain stripped.
Do not ship the `-c dbg` output.

All tests are offline and deterministic: loopback mock OpenAI SSE servers,
injected memory input, and fake terminals/streams. No external network,
wall-clock, or random dependencies are used for assertions.
