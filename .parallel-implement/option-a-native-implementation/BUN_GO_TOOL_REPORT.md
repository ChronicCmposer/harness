# Bun build: shell script → Go tool

Date: 2026-12-08
Scope: replace `third_party/bun/bun_build.sh` (invoked by `ctx.actions.run_shell`)
with the pure-Go `//third_party/bun:bun_build_tool`, invoked by
`ctx.actions.run`. The pinned Bun toolchain, the plugin package, patch semantics,
and unrelated files are unchanged.

Status: **Complete and verified.** The build action no longer runs a shell; the
rebuilt plugin tree, the plugin import smoke, and the native ORT q8 inference
smoke all pass.

## 1. Exact gate results

All commands run from `/var/lib/opencode/dev/harness`.

```text
$ bazel build //third_party/bun:bun_build_tool
Target //third_party/bun:bun_build_tool up-to-date:
  bazel-bin/third_party/bun/bun_build_tool_/bun_build_tool
Build completed successfully

$ bazel test //third_party/bun:all --test_output=errors
//third_party/bun:bun_build_tool_test  PASSED in 0.1s
Executed 1 out of 1 test: 1 test passes.

$ bazel build //third_party/opencode-magic-context:plugin
# bun build emitted index.js + 7 worker entry points, chunk files, and the
# two sidecar copies; target up-to-date.
Target //third_party/opencode-magic-context:plugin up-to-date:
  bazel-bin/third_party/opencode-magic-context/rebuilt.dir
Build completed successfully

$ bazel build //core:opencode_image
Target //core:opencode_image up-to-date:
  bazel-bin/core/opencode_image
Build completed successfully

$ bazel test //third_party:verifier_test --test_output=errors
//third_party:verifier_test  PASSED in 0.0s
Executed 1 out of 1 test: 1 test passes.
# (also re-run with --nocache_test_results: PASSED)

$ ./tools/verify.sh
...
//third_party:verify_bun  PASSED in 0.0s
Executed 1 out of 28 tests: 28 tests pass.
VERIFY_EXIT=0

$ bazel test //core:opencode_image_test --test_output=errors
//core:opencode_image_test  PASSED in 3.3s
Executed 1 out of 1 test: 1 test passes.
# (also re-run with --nocache_test_results: PASSED in 3.5s)
```

### Plugin import smoke (built TreeArtifact)

```text
$ cd bazel-bin/third_party/opencode-magic-context/rebuilt.dir
$ <pinned-bun> -e 'const m=await import("./dist/index.js"); console.log(JSON.stringify(Object.keys(m.default)))'
["id","server","setup"]
```

### Native ORT q8 inference smoke (composed image, bwrap + BUN_BE_BUN=1)

Composed `opencode_rootfs.tar.gz` + the four `magic_context_*_tar.tar` layers
into a scratch rootfs, then ran a probe that creates an `InferenceSession` from
`models/.../model_quantized.onnx` and runs 16 tokens:

```text
ORT_INFER inputs=input_ids,attention_mask,token_type_ids
ORT_INFER last_hidden_state dims=[1,16,384] type=float32
EXIT=0
```

### Produced tree equivalence

- `rebuilt.dir/dist`: **135 files**, including `index.js`, the 7 worker entries
  (`embedding-worker.js`, `embedding-worker-process.js`, `migration-worker.js`,
  `auto-search-worker.js`, `raw-ordinal-warmup-worker.js`,
  `compaction-marker-candidates-worker.js`, `chunk-embedding-write-worker.js`),
  and the emitted `transformers.node-*.js` chunk.
- Sidecars present: `dist/transformers-web.js` (917,165 B) and
  `dist/transformers-node-wasm.js` (978,177 B).
- `index.js`, `tui.js`, `package.json`, `src/`, `node_modules/`, `LICENSE`,
  `NOTICE` all present at the tree root. The plugin `node_modules/` contains
  `ai-tokenizer`, `flatbuffers`, `guid-typescript`, `long`, `onnxruntime-web`,
  `@opencode-ai`, `platform`, `@protobufjs`, `protobufjs`, `zod`.
  (`onnxruntime-node`/`onnxruntime-common` are supplied by the separate
  `magic_context_onnxruntime_tar` image layer, unchanged.)

## 2. Files changed

- **Added** `third_party/bun/bun_build_tool/main.go` — CLI parsing + orchestration
  (stage, exec Bun, sidecars, top-level copies, node_modules, LICENSE/NOTICE).
- **Added** `third_party/bun/bun_build_tool/copy.go` — `copyFile`/`copyTree`
  helpers (mode-preserving, symlink-preserving).
- **Added** `third_party/bun/bun_build_tool/main_test.go` — CLI, assembly, error
  cases, and mode/symlink preservation tests (fake Bun via test-binary re-exec,
  no shell).
- **Rewritten** `third_party/bun/bun_build.bzl` — `_script` + `run_shell` →
  `_tool` (`executable = True, cfg = "exec"`,
  `default = Label("//third_party/bun:bun_build_tool")`) + `ctx.actions.run`;
  named `--` flags instead of positional/`--externals` parsing.
- **Updated** `third_party/bun/BUILD.bazel` — explicit
  `load("@rules_go//go:def.bzl", "go_binary", "go_library", "go_test")`;
  `go_library`/`go_binary` (`bun_build_tool`, `pure = "on"`)/`go_test`; removed
  `bun_build.sh` from `exports_files`.
- **Updated** `third_party/bun/README.md` — documents `bun_build_tool/`.
- **Deleted** `third_party/bun/bun_build.sh`.
- **Unchanged**: `third_party/verifier.go` and `third_party/verifier_test.go` —
  grep found no `bun_build.sh` / `run_shell` references, so verification already
  matches the new rule and needed no edit.
- **Unchanged**: Bun pin/toolchain, plugin package/extension, patch semantics,
  and all unrelated pre-existing uncommitted work.

## 3. Shell → Go CLI / behavior mapping

| Shell (`bun_build.sh`) | Go (`bun_build_tool`) |
| --- | --- |
| positional `BUN BASE OUT LICENSE NOTICE -- ENTRIES... --externals EXTERNAL...` | named, repeatable `--bun --base --out --license --notice --entry... --external...` |
| `_abspath` on the five paths | `filepath.Abs` at the parse boundary |
| `${#entries[@]} -eq 0` → exit 1 | parse rejects with “no entry points supplied” (exit 2) |
| `mktemp -d` (`TMPDIR`-aware) + `trap rm -rf` | `os.MkdirTemp("", …)` + `defer os.RemoveAll` |
| `HOME=$work/home`, `BUN_INSTALL_CACHE_DIR=$work/bun-cache`, `NO_COLOR=1` | same three keys, replacing any inherited values |
| `mkdir -p $HOME $cache $out` | `os.MkdirAll` for home/cache/out/staged src |
| `cp -a dist`, `cp index.js tui.js package.json`, optional `cp -a src` into `$work/src` | `copyTree`/`copyFile` into `$work/src` (modes + symlinks preserved) |
| `cd $work/src`; `bun build <entries> --outdir OUT/dist --target node --format esm --splitting --entry-naming '[name].[ext]' [--external …]` | `exec.Command(bun, "build", …)`, `Dir = staged src`, same flags/order |
| missing pre-patched sidecar → exit 1 | missing `transformers-web.js` / `transformers-node-wasm.js` → descriptive error |
| `cp` sidecars into `OUT/dist` | `copyFile` into `OUT/dist` |
| `cp index.js/tui.js/package.json` into `OUT` | `copyFile` into `OUT` |
| optional `cp -a src` into `OUT/src` | `copyTree` when staged src exists |
| missing `node_modules` → exit 1 | “expected pre-assembled node_modules next to …” |
| `cp -a node_modules` into `OUT` | `copyTree` (modes + symlinks preserved) |
| `cp LICENSE/NOTICE` | `copyFile` |

Bazel wiring:

```starlark
ctx.actions.run(
    inputs = ctx.files.srcs + [base, license, notice],
    tools = [bun, ctx.executable._tool],
    outputs = [out],
    executable = ctx.executable._tool,
    arguments = [...],
    mnemonic = "BunBuild",
)
```

## 4. Proof the shell path is gone

```text
$ grep -rn "bun_build.sh\|run_shell" third_party/bun third_party/opencode-magic-context
none

$ bazel aquery //third_party/opencode-magic-context:rebuilt --output=text
  Outputs: [bazel-out/aarch64-fastbuild/bin/third_party/opencode-magic-context/rebuilt.dir (TreeArtifact)]
  Command Line: (exec bazel-out/linux_aarch64-opt-exec-ST-.../third_party/bun/bun_build_tool_/bun_build_tool \
    --bun .../external/+bun+bun/bun \
    --base .../package.json --out .../rebuilt.dir ... --entry dist/index.js ...)
```

The only remaining `bun_build.sh` mention in the repo is the historical
`D1_REPORT.md`, which is intentionally not rewritten.

## 5. Self-review — behavior equivalence and error cases

- **Flag mapping:** exact Bun flag order and values preserved (entries first,
  then `--outdir --target node --format esm --splitting --entry-naming`), with
  each `--external` appended. Verified by `TestRunAssemblesTree` against the fake
  Bun argument dump and by the real build output.
- **Env/cwd:** `HOME`, `BUN_INSTALL_CACHE_DIR`, `NO_COLOR=1` set, cwd is the
  staged `src`; test asserts the values and cwd.
- **Sidecars:** both copied; missing one fails with the sidecar name.
- **node_modules:** required; missing fails before copying.
- **No entries:** rejected at parse.
- **Bun failure:** surfaced as `bun build failed: …` (non-zero exit).
- **Negatives tested:** missing sidecar, missing node_modules, simulated bun
  failure, missing required flags, stray positional, unknown flag.
- **Modes/symlinks:** `copyTree` preserves directory/file modes and reproduces
  symlinks; covered by `TestCopyTreePreservesModesAndSymlinks`.
- **Repository state:** only `third_party/bun/` (already untracked from the prior
  task) changed; no unrelated tracked file was modified by this pass.

## 6. Remaining / newly discovered defects

New this pass (added to `DEFECTS.md`):

| ID | Severity | Status | Rationale / repro |
| --- | --- | --- | --- |
| G1 | Low | Accepted | The Go tree copy preserves content, modes, and symlinks but not timestamps, ownership, or intra-tree hardlinks that GNU `cp -a` would keep. No effect on the TreeArtifact content or the image; repro: `diff -r` an output vs. staged tree (equal), `stat` mtimes differs. |
| G2 | Low | Accepted | `D1_REPORT.md`/`HANDOFF.md` still describe `bun_build.sh`; they are historical and were not rewritten per instructions. The live `README.md` and this report describe the Go tool. |
| G3 | Low | Open | `third_party/verifier.go` does not assert the absence of `run_shell`/`bun_build.sh` in `bun_build.bzl`, so a future regression could reintroduce a shell action without a failing test. Current proof is the manual `grep` + `bazel aquery` above. Remediation: add a verifier/rule check if this invariant must be enforced in CI. |

No existing defect's status changes due to the shell→Go port: D4/R3 concern
host tools used at *repository fetch* time (unchanged); the build action's shell
dependency is now gone. Separately, while running the gates, **D3 was re-verified
as Fixed**: `bazel test //third_party:verify_cpython --nocache_test_results`
passes and `./tools/verify.sh` is 28/28 (exit 0), so its `DEFECTS.md` row was
updated from "Pre-existing / Open" to "Fixed".

## 7. Assumptions / risks

- The tool derives package siblings from the `--base` path, exactly as the shell
  did; correctness still depends on `srcs` materializing the package tree beside
  `package.json` in the exec sandbox (unchanged contract).
- `os.MkdirTemp` honors `TMPDIR`; under Bazel the sandbox temp dir is used, and
  the work dir is removed on success or failure.
- Bun output remains non-bit-stable across versions (existing R2); the Go port
  does not change the generated JavaScript.
- `copyTree` fails on sockets/FIFOs/device files instead of silently skipping
  them; the package trees contain only regular files, directories, and symlinks.
- No shell is invoked by the action; the Go tests also avoid a shell by using
  the test binary as a fake Bun.
