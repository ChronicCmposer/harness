# Work Report — Bun Third-Party Toolchain Concept Map

Documentation-only task. No repository build files were modified. Deliverables:

- `CONCEPT_MAP.md` — the ASCII concept map plus a reading note.
- `REPORT.md` — this report, self-review, and defect log.

Inputs read to confirm repo convention: the map skill
(`/var/lib/opencode/.config/opencode/skill/ascii-concept-maps/SKILL.md`),
`AGENTS.md`, `third_party/README.md`, `third_party/yq/*`,
`third_party/opencode/*`, `third_party/template/*`, `third_party/BUILD.bazel`,
`third_party/verify.bzl`, `third_party/verify_rule.bzl`, relevant slices of
`third_party/verifier.go`, `MODULE.bazel`, `.bazelrc`, and `platforms/BUILD.bazel`.

## What was mapped

The map follows the requested chain exactly:

1. Upstream `oven-sh/bun` v1.4.4 releases, forking glibc vs musl assets.
2. `third_party/bun/pin.json` as the single source of truth.
3. The module extension repository rule and generated external `@bun` repo.
4. Toolchain registration in `MODULE.bazel` (`toolchain_type`, `bun_toolchain`,
   `toolchain()`, `register_toolchains`).
5. The `bun_build` rule consuming that toolchain.
6. The magic-context rebuild pipeline: pinned npm tarball → P1/P2 patches →
   multi-entry `bun build` → copy transformer files → assemble pinned runtime
   packages → artifact.
7. Verification via `verify_bun` and `tools/verify.sh`.
8. A compact side panel with sourcing options A/B/C, plus an effort/risk legend.

## Design in prose

Bun enters the repo under the existing `third_party/<name>/` convention. A
`pin.json` holds name, version, upstream URL, sha256, owner repo, and asset; for
Bun it must pin the **glibc** `bun-linux-aarch64.zip` asset (51,644,673 B,
sha256 `baa6bb36…c7850e`), whose internal binary is
`bun-linux-aarch64/bun`. The musl asset (47,867,331 B, sha256
`57f01b02…f65009`) is dynamically linked to `/lib/ld-musl-aarch64.so.1` and
fails to exec on this glibc 2.43 host, so it is diagnostic only and is marked
rejected in the map. The module extension reads the pin, downloads and extracts
the zip, and generates the external `@bun` BUILD from code; `MODULE.bazel` wires
it with `use_extension` / `archive` / `use_repo` and registers the toolchain.

The toolchain layer defines `toolchain_type`, a `bun_toolchain` rule returning
`platform_common.ToolchainInfo(bun = ctx.executable.bun)`, and a `toolchain()`
target whose `exec_compatible_with` is only `@platforms//os:linux` and
`@platforms//cpu:aarch64`. Keeping constraints to OS/CPU lets the toolchain
match the existing musl-labelled execution platform and avoids over-excluding
hosts. Registration must live in `MODULE.bazel`; downstream packages then
consume `//third_party/bun:toolchain_type`.

The `bun_build` rule takes `srcs`, `entry_points`, and `externals`, requests the
Bun toolchain, declares a directory output, and runs `bun build` in a sandbox
with `HOME` and `BUN_INSTALL_CACHE_DIR` set. It passes the verified flag set:
`--target node --format esm --splitting`, `--entry-naming '[name].[ext]'`, and
`--external` for `onnxruntime-web`, `onnxruntime-node`, `sharp`, and
`@opencode-ai/plugin`. The empirical build used eight entries, no
`node_modules`, and produced 133 files / 11 MB.

For magic-context, the pipeline pins
`@cortexkit/opencode-magic-context@0.49.125` (tarball sha256
`f248b098…ebc7`). Before building it patches the published dist twice: P1 wraps
`requireFromHere("onnxruntime-node")` in try/catch; P2 treats
`cannot find package 'sharp'` as native-unavailable so the loader falls back to
WASM. It then runs the multi-entry Bun build, copies `transformers-web.js` and
the patched `transformers-node-wasm.js` (loaded by variable URL, not emitted by
Bun), and assembles the runtime-only closure: trimmed `onnxruntime-web`
(~14 MB, including the ~13 MB `ort-wasm-simd-threaded.wasm`), `ai-tokenizer`
(~4.7 MB), `onnxruntime-common`, `flatbuffers`, `protobufjs`, `@protobufjs/*`,
`long`, `platform`, and `guid-typescript`. `@opencode-ai/plugin` is imported
only by `dist/index.js`, so it can stay host-provided or be inlined from its
~49 KB tarball. Option A (pin each runtime tarball, no `bun install`) is the
recommended hermetic path; B uses an offline locked `bun_install` rule; C ships
one prebuilt vendor tree. Total effort is about 3–5 engineer-days.

Verification uses the existing machinery: `third_party_verify_all` will
auto-generate `//third_party:verify_bun` from the pin, BUILD, and extension, and
`tools/verify.sh` runs `bazel build //...` plus `bazel test //third_party/...`.
That verifier checks pin fields and generated BUILD shape, not toolchain or
`bun_build` semantics, so it must be extended (or explicitly overridden).

## Self-review

### (a) Diagram width, alignment, and legend

Measured programmatically on the final canvas, not by eye:

- **Width: 79 columns** (limit 100; target 80). Every line is `rstrip()`-ed.
- **Height: 154 lines** in one fenced `text` block.
- **No tabs.** **No East-Asian wide/fullwidth glyphs.** The only non-ASCII
  characters are the declared box-drawing set `─│┌┐└┘├┤┬┴┼` and `▼`.
- Grid: main stages share left edge 0 with width 64; the two release boxes are
  34 wide at columns 0 and 38; the verification box is 55 wide at column 0 and
  the options side panel is 23 wide at column 56; the legend is 64 wide. All
  box rows begin and end with `│`; top/bottom rows are unbroken.
- Arrowheads are on their own rows (`▼` never stamped on `─` or a border). Fan
  connector row fills exactly from child centre 17 to child centre 55.
- Legend defines every glyph/edge type used (`─ │`, `▼`, box/junction set), the
  severity codes `[C] [H] [M] [L]`, the `[REJ]`/`[selected]` path markers, and
  the effort figure. Assumptions and quantity definitions are inside the block.

Self-review fixes are logged as S01–S06 below: initial missing arrowheads,
overlapping release boxes, mixed `->`/`▼` vocabulary, omitted BUILD/alias
convention, a bottom options panel instead of the requested side panel, and a
missing artifact-sha note.

### (b) Factual claim check against the authoritative facts

| # | Claim in map | Authoritative fact | Verdict |
|---|---|---|---|
| 1 | GLIBC asset `bun-linux-aarch64.zip`, 51,644,673 B, sha `baa6bb36…c7850e`, binary `bun-linux-aarch64/bun` | Same URL, size, sha256, inner path; runs on host | Match |
| 2 | MUSL asset `…-musl.zip`, 47,867,331 B, sha `57f01b02…f65009`, binary `…-musl/bun` | Same; dynamically linked to `/lib/ld-musl-aarch64.so.1`, fails here | Match |
| 3 | Version 1.4.4; magic-context needs Bun ≥1.4.2 | Version 1.4.4; upstream requires ≥1.4.2 | Match |
| 4 | Pin fields name/version/upstream/sha256/owner_repo/asset; BUILD exports pin+extension, config_setting, manual alias | Repo convention in `third_party/yq/pin.json`, `third_party/yq/BUILD.bazel:18-42`, `third_party/opencode/BUILD.bazel` | Match |
| 5 | Extension reads pin, `ctx.download_and_extract`, generates external BUILD from code | `third_party/template/template-module-extension.bzl`, `third_party/yq/yq-module-extension.bzl` | Match |
| 6 | `toolchain_type`, `bun_toolchain` returning `ToolchainInfo(bun=…)`, `toolchain()` exec constraints, `register_toolchains` in MODULE.bazel | Stated as Bazel-docs-confirmed; registration only in MODULE.bazel | Match |
| 7 | `bun_build` attrs, toolchain, directory output, sandbox env, external flags | Given design; flag set empirically run | Match |
| 8 | 8 entries; 133 files / 11 MB; zero node_modules | Verified invocation and result | Match |
| 9 | magic-context 0.49.125, tarball sha `f248b098…ebc7` | Given pinned base | Match |
| 10 | P1 try/catch `onnxruntime-node`; P2 `sharp` → native-unavailable → WASM | Given patch definitions | Match |
| 11 | Copy `transformers-web.js` + patched `transformers-node-wasm.js`; not Bun-emitted | Given rebuild specifics | Match |
| 12 | Runtime closure/sizes; plugin imported only by index; A/B/C; ~3–5 days | Given authoritative facts | Match |
| 13 | Verification is `verify_bun` + `tools/verify.sh`; verifier lacks bun/toolchain concepts | `third_party/verify.bzl:24-58`, `tools/verify.sh`, `third_party/verifier.go:473-485`; only LLVM/Python registered in `MODULE.bazel:113-121` | Match |
| 14 | glibc/musl platform split | Brief says target musl, host glibc. Checked-in `.bazelrc:8,13` actually sets target musl and extra exec platforms **gnu+musl**, not musl only | Map claim holds; brief's flag detail stale (D12) |

## Defect log

| ID | Severity | Category | Description | Evidence | Remediation | Status |
|---|---|---|---|---|---|---|
| D01 | Critical | Platform | Musl Bun is dynamically linked and cannot exec on the glibc host; pinning it would break every `bun_build` action. | Fact: musl zip sha `57f01b02…`; binary needs `/lib/ld-musl-aarch64.so.1`; host has no such loader. | Pin the glibc asset (used in design) or run Bun inside a musl image; never select musl for exec here. | Mitigated in design |
| D02 | High | Bazel | Bazel sandbox has no network; any runtime dep not pre-pinned fails the action, and `bun install` needs an offline cache/lockfile. | Fact: verified build used zero `node_modules`; `bun_build` runs in sandbox; `.bazelrc:8`. | Use option A (pin each tarball), keep non-JS deps `--external`, or provide a locked offline cache (option B). | Open |
| D03 | High | Reproducibility | `bun build` output is not bit-reproducible across Bun versions; the 133-file/11 MB result is only for 1.4.4. | Fact: no cross-version reproducibility; map row 6c records 1.4.4 output. | Pin Bun 1.4.4 exactly and verify the produced artifact sha after build; re-baseline on upgrades. | Open |
| D04 | High | Toolchain / Repo-convention | No toolchain precedent in the repo, and `verifier.go` has no `bun_build` or toolchain concept, so auto-verification cannot validate the new rule. | `MODULE.bazel:113-121` registers only LLVM/Python; `third_party/verifier.go:473-485` checks extension only; `third_party/verify.bzl:24-58`. | Add a documented toolchain pattern and extend the verifier (or an explicit override) for `bun_build`/toolchain targets. | Open |
| D05 | Medium | Supply-chain | Tool adds ~52 MB zip / ~100 MB extracted; vendor tree is ~23 MB. | Fact: glibc zip 51,644,673 B; extracted ~100 MB; vendor ~23 MB. | Cache the external repo; keep runtime closure trimmed (~23 MB). | Accepted |
| D06 | Medium | Supply-chain | The exec tool is a trusted prebuilt binary, not source-built. | Fact: upstream release zip; Bun publishes signed `SHASUMS256.txt.asc` (key `F3DCC08A…A7B22B59`). | Verify GPG-clearsigned SHASUMS and pin sha256/binary hash; record provenance in README/NOTICE. | Mitigated |
| D07 | Medium | Platform / Repo-convention | Target platform is musl while the exec host is glibc; latent inconsistency for any host tool. | `.bazelrc:8` targets musl; `.bazelrc:9-13` adds glibc exec platform; host is glibc. | Declare Bun execution on the glibc platform; keep target musl only for static output; document the split. | Mitigated |
| D08 | Low | Bazel / Toolchain | Over-constraining `target_compatible_with` on the toolchain can wrongly exclude hosts. | Bazel toolchain selection facts; `third_party/yq/BUILD.bazel:32-42` shows the repo's manual-alias gate pattern. | Use `exec_compatible_with` os/cpu only; avoid `target_compatible_with` unless truly target-specific. | Mitigated |
| D09 | Low | Reproducibility | The entry list and P1/P2 patches track a published dist and can drift on upstream bumps. | Fact: patches target 0.49.125 published dist; 8 entries. | Pin tarball sha, add a rebuild smoke test, and review entries/patches on every version bump. | Open |
| D10 | Medium | Bundling | `@opencode-ai/plugin` is externalized but only `dist/index.js` imports it; if the host does not provide it, the entry fails at runtime. | Fact: index imports it; workers import it 0 times; ~49 KB tarball. | Inline the pinned 49 KB tarball, or make host-provided plugin an explicit runtime contract. | Open |
| D11 | Medium | Bundling | `transformers-web.js` and patched `transformers-node-wasm.js` are not emitted by Bun; forgetting the copy breaks variable-URL loading. | Fact: files loaded by variable URL, not emitted by `bun build`. | Make the copy an explicit, tested step of the rebuild target. | Mitigated in pipeline |
| D12 | Low | Docs | Brief said `.bazelrc` sets only `//platforms:linux_aarch64_musl` for extra exec platforms; checked-in file lists gnu+musl. | `.bazelrc:13` vs task brief. | Correct the brief; map relies on the authoritative target-musl/host-glibc facts, not the flag text. | Open |
| S01 | Low | Docs (map) | Initial render had no `▼` between stages: boxes were placed on the arrow row, overwriting arrowheads. | Self-review of first canvas; fixed in final diagram (e.g. rows 30-31, 40-41). | Do not decrement the row after `stem()`; re-render and re-check. | Fixed |
| S02 | Medium | Docs (map) | The glibc and musl release boxes were drawn at different top rows, overlapping the pin box and mangling rows. | Self-review of first render; final diagram rows 13-20 share one top row. | Draw sibling boxes at one shared top row with equal heights. | Fixed |
| S03 | Low | Docs (map) | Early draft mixed textual `->` with the `▼` glyph vocabulary, against the one-vocabulary rule. | Self-review; final diagram uses "then"/"means"/"returns" instead. | Use words for in-label sequencing; reserve arrows for edges. | Fixed |
| S04 | Low | Docs (map) | First draft omitted the `BUILD.bazel` exports/config_setting/manual-alias convention. | Self-review against `third_party/yq/BUILD.bazel:18-42`; final diagram row 37. | Add the BUILD convention line to the extension stage. | Fixed |
| S05 | Low | Docs (map) | Options A/B/C were initially a bottom three-column panel, not the requested compact side panel. | Self-review; final diagram rows 118-138 place a 23-wide panel beside VERIFY. | Render options as a side panel beside the verification stage. | Fixed |
| S06 | Low | Docs (map) | First draft did not state that the rebuilt artifact sha must be checked, an omitted reproducibility edge. | Self-review; final diagram rows 136-137. | Add artifact-sha verification to the VERIFY box. | Fixed |

## Severity counts

| Severity | Count |
|---|---|
| Critical | 1 |
| High | 3 |
| Medium | 6 |
| Low | 8 |
| **Total** | **18** |

Design defects: 12 (D01–D12). Self-review/map defects: 6 (S01–S06), all fixed.
