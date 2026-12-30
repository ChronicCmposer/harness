# skills

Selected OpenCode skills migrated from the global profile into repository
`skills/` and packaged for the container at `/config/opencode/skills`.

## Included skills

`api-contracts-philosophy`, `ascii-concept-maps`, `code-philosophy` (core),
`code-review`, `concurrency-philosophy`, `data-schema-philosophy`, `dnn-latest`,
`engineering-blog-trends`, `frontend-philosophy`, `grilling`,
`internal-logic-philosophy`, `plan-protocol`, `save-youtube-playlist`,
`session-memory-checkpoint`, `testing-philosophy`, `video-search`.

`code-philosophy/design-doc-template.md` is an optional template projects may
copy; it is not a skill.

Other skills (`prune-opencode-db`, `bazel-agents`, `parallel-inbox`,
`stackctl-logs` are global skills; `plan-review` is a profile skill) and
commands are intentionally not copied.

## Repository vs runtime packaging

- Tests and fixtures stay in the repository (for example
  `video-search/tests/`) but are excluded from the runtime deployment archive.
- Per-skill `node_modules`, `__pycache__`, `.parallel-implement`,
  `channels.txt.lock`, and shell scripts are not committed. The upstream
  `video-search/tests/capture_fixtures.sh` was intentionally omitted to keep the
  repository free of `.sh` scripts.
- `//skills:skills_runtime_tar` packages runtime files under
  `config/opencode/skills/...`, including the shared Playwright client package
  at `config/opencode/skills/node_modules/playwright` and
  `config/opencode/skills/node_modules/playwright-core` from
  `//third_party/playwright:node_modules` for `dnn-latest` and
  `engineering-blog-trends`.
- The deployment archive merges `//skills:skills_runtime_tar`; the OpenCode
  config points `skills` at `/config/opencode/skills`.

## Container adaptations

| Area | Adaptation |
| --- | --- |
| Host skill paths | Replaced legacy host-specific absolute skill paths with `/config/opencode/skills/...`. |
| Playwright resolution | Browser scripts use bare `import("playwright")` and resolve the shared package upward from `skills/node_modules`; no per-skill install or npm/bun install runs at runtime. |
| Remote browser | `dnn-latest/scripts/collect.mjs` and `engineering-blog-trends/scripts/collect.mjs` read only `PLAYWRIGHT_WS_ENDPOINT`; when set they call `chromium.connect(endpoint)`. When unset they keep the local `chromium.launch({ headless: true })` path for development/tests. `video-search` uses the `browse` skill instead. |
| Python | Shebangs and docs use unversioned `python3`; `video-search` `require_python()` enforces the minimum supported Python version, and the image provides the CPython runtime pinned in `third_party/cpython/pin.json`. `save-youtube-playlist` is standard-library Python 3. |
| JavaScript runtime | User-facing commands use `bun` (available at `/bin/bun` in the image); `video-search` manual fallback uses `--js-runtimes bun:/bin/bun`. |
| YouTube OAuth config | Default `SAVE_YT_CONFIG` is `/data/save-youtube-playlist` in `save-youtube-playlist`, `video-search` OAuth helpers, and docs. No credentials are committed. |
| Video-search cache | Default cache directory is `$XDG_CACHE_HOME/video-search`, falling back to `/cache/video-search` when `XDG_CACHE_HOME` is unset (the image sets `XDG_CACHE_HOME=/cache`). |

Skill content is otherwise preserved. Tests under `video-search/tests/` remain
runnable on the repository host with Python 3 and Node/Bun.
