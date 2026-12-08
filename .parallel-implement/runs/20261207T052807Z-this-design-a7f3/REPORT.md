STATUS: DONE artifact 65cde2e750e9a4be00f91113e4ec9a44464e06f22e2b264ce1082820ba31aa24 on working-tree
env-fidelity: not-required — no lane glob matched
canary: not-required
defects: 8 records (8 unique) — logic 4, process 2, interface 1, observability 1 — open: 7 (>=MAJOR 0) — duplicates: 0 — recurrences: 0 — carried: 7 — waived: 0

## Waves

| wave | status | gate |
|---|---|---|
| 1 | passed | state/waves/1.gate.md |
| 2 | passed | state/waves/2.gate.md |
| 3 | passed | state/waves/3.gate.md |
| 4 | passed | state/waves/4.gate.md |

All four manifest waves have passed gates. The terminal verify `state/waves/verify.gate.md` is passed for `//core:opencode_tarball` at artifact `65cde2e750e9a4be00f91113e4ec9a44464e06f22e2b264ce1082820ba31aa24` on `working-tree`.

## Defects

| id | discovered_by | location | severity | root_class | ef_item | why_missed | duplicate_of/supersedes | disposition |
|---|---|---|---|---|---|---|---|---|
| D1 | review-1-1 | MODULE.bazel.lock:103-104 | MEDIUM | process | - | lane treated the Bazel-regenerated lockfile as a derived artifact exempt from its declared write globs | - | open (carried at wave 1) |
| D2 | review-2-1 | third_party/curl/overlay/lib/curl_config.h:885 | MAJOR | interface | - | lane verification only built/linked libcurl.a and printed curl_version; no HTTPS/TLS capability assertion | - | closed by D2.fix.md |
| D3 | review-2-1 | third_party/git/git-module-extension.bzl:93 | MEDIUM | logic | - | backslash guard over-escaped when copied from a sibling extension; the only real pin has no backslash | - | open (carried at wave 2) |
| D4 | review-2-1 | third_party/bash/bash-module-extension.bzl:421-422,436 | MEDIUM | process | - | repository-rule fetch depends on host `patch` and `find`; only the scratch host was exercised | - | open (carried at wave 2) |
| D5 | review-2-1 | third_party/ca-certificates/convert.go:119-120,185,203-208 | LOW | logic | - | fixtures use single-word CKA_LABEL values, so multi-word labels are untested | - | open (carried at wave 2) |
| D6 | review-2-1 | third_party/bash/bash-module-extension.bzl:200,230 | LOW | logic | - | scratch build passed, so the duplicate srcs/textual_hdrs listing was never surfaced | - | open (carried at wave 2) |
| D7 | review-2-1 | third_party/busybox/overlay/include/autoconf.h:7731-8023 | LOW | logic | - | build/test passed, so the config drift and README claim were never cross-checked | - | open (carried at wave 2) |
| D8 | review-2-1 | third_party/busybox/busybox-module-extension.bzl:126-152 | LOW | observability | - | the count in the record was never asserted against the list | - | open (carried at wave 2) |

Eight defect records, all unique (no `duplicate_of` and no `supersedes` links). D2 is the only MAJOR and is closed by `state/defects/D2.fix.md`; the remaining seven are open MEDIUM/LOW debt carried at the wave gates.

## Quarantine events

Two quarantine events are counted by `metrics.json` (`state/{waves,defects,canary}/*.invalid-*`):

- `state/waves/2.review-1.md.invalid-20261207T083000Z` — a review record rejected by `validate.py --run`; the wave re-entered review and the accepted `state/waves/2.review-1.md` was written.
- `state/defects/D2.fix.md.invalid-20261207T083000Z` — a fix record rejected by `validate.py --run`; it was rewritten as the accepted `state/defects/D2.fix.md`.

Lane-record quarantines (not counted in `quarantine_events`, which scans only waves/defects/canary):

- `state/lanes/w1-verifier.done.md.invalid-20261207T055118Z`
- `state/lanes/w2-bash.done.md.invalid-20261207T064200Z`

## Uncovered env-fidelity classes

The run is not env-fidelity-qualifying (`env_fidelity: not-required`, basis `no lane glob matched`). EF9 (readiness & observability) and EF10 are not applicable: this is a build-only image/artifact run with no egress or publish pacing, no live service, and no rollout/deploy seam.

## Rework

| lane | attempts | outcome |
|---|---|---|
| w1-verifier | 2 | attempt 1 quarantined as an invalid done record; re-run attempt 2 accepted |
| w1-toolchain | 2 | attempt 1 superseded by operator decision A (only the concrete aarch64 toolchain is registered); attempt 2 accepted |
| w2-git | 3 | attempts 1-2 genrule/trial; attempt 3 fixed the musl `REG_STARTEND` failure via bundled `compat/regex` and was re-reviewed |
| w2-bash | 3 | attempt 1 quarantined as invalid; attempt 2 still genrule-based; attempt 3 committed overlay `cc_binary` after the no-genrule directive |
| w2-zlib | 1 | accepted first pass |
| w2-openssl | 2 | attempt 1 genrule; attempt 2 committed-overlay static `cc_library` after the no-genrule directive |
| w2-curl | 3 | attempt 1 superseded; attempt 2 `--without-ssl --without-zlib` (D2); attempt 3 `--with-openssl --with-zlib` closed D2 |
| w2-expat | 2 | attempt 1 genrule; attempt 2 committed-overlay static build after the no-genrule directive |
| w2-ca | 2 | attempt 1 genrule; attempt 2 custom `certificate_bundle` rule after the no-genrule directive |
| w2-busybox | 2 | attempt 1 genrule; attempt 2 committed-overlay real `cc_binary` after the no-genrule directive |
| w3-module | 2 | attempt 1 hit the git musl `REG_STARTEND` failure; attempt 2 after w2-git attempt 3 fixed it |
| w4-core | 1 | accepted first pass |

Retry reasons in brief: invalid done-record quarantine (w1-verifier, w2-bash), the operator no-genrule directive that retasked all affected wave-2 packages to committed overlays (w2-bash/openssl/curl/expat/ca/busybox/git), the curl TLS MAJOR defect D2 fixed in `w2-curl` attempt 3, and the git musl `REG_STARTEND` fix in `w2-git` attempt 3.

- Lane denominator used for first-pass lane yield: 12 manifest lanes; 3 lanes (w2-zlib, w4-core and no other) passed on attempt 1 => 0.25.
- First-pass wave yield: 3 of 4 waves (waves 2, 3, 4) gated without a wave-level rework cycle => 0.75.
- Retry spend share (rework cost share): 0.35.
- `recurrences: 0`

## Run health

| metric | value | target |
|---|---|---|
| first-pass wave yield | 0.75 | >= 0.70 |
| first-pass lane yield | 0.25 | >= 0.80 |
| evidence-defect share | 0.0 | <= 0.20 |
| verify escapes | 0 | 0 |
| rework cost share | 0.35 | <= 0.20 |
| operator interventions | 1 | - |

<!-- RECORD-COMPLETE -->
