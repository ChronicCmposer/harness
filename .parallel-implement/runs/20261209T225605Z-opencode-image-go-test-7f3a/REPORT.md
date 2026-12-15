STATUS: DONE artifact e8b74907471e992cad3a197a2a6735484a61ca43e9cc4b35ade589e2d52b3f2e on e4b274c91b41375c2d488682aae595ea9bb01d17
env-fidelity: not-required — no lane glob matched
canary: not-required
defects: 0 records (0 unique) — - — open: 0 (>=MAJOR 0) — duplicates: 0 — recurrences: 0 — carried: 0 — waived: 0

## Waves
| wave | lane | result | verify |
|---|---|---|---|
| 1 | w1-impl | clean (attempt 2; attempt 1 record quarantine) | passed |

## Contract
Contract authored for the run; no amendments.

## Orchestrator inbox
0 open, 0 resolved; orphans 0.

## Verify
| key | command | exit |
|---|---|---|
| build | bazel build //... --jobs=4 | 0 |
| test | bazel test //third_party/... //core/... --jobs=4 | 0 |
| verify | ./tools/verify.sh | 0 |

- artifact target: //core:opencode_tarball
- artifact path: bazel-bin/core/opencode_tarball/tarball.tar
- artifact sha256: e8b74907471e992cad3a197a2a6735484a61ca43e9cc4b35ade589e2d52b3f2e
- commit: e4b274c91b41375c2d488682aae595ea9bb01d17
- failures: run-caused=0 baseline=0
- verification_debt: none

## Canary
not-required

## Defects
| id | discovered_by | location | severity | severity_basis | root_class | ef_item | why_missed | duplicate_of/supersedes | fix/waiver/open |
|---|---|---|---|---|---|---|---|---|---|

## Uncovered env-fidelity classes
None (non-qualifying run). D26 explicitly accepted: inline glibc map unchanged; a host-independent tar test is out of this migration's write surface.

## Quarantine events
None under state/waves, state/defects, state/canary. Note: state/lanes/w1-impl.done.md.invalid-20261209T231120Z is a lane-record quarantine (superseded attempt 1, content unchanged), outside the required scan.

## Rework
- w1-impl: attempt 1 invalid `produced:` grammar → quarantined; attempt 2 complete.
- retry reasons: none beyond the lane-record re-emission.
- recurrences: 0
- lane denominator: 1
- retry spend share: 0
- No wave retry occurred.

## Run health
| metric | value | target |
|---|---|---|
| first-pass wave yield | 1.0 | >= 0.70 |
| first-pass lane yield | 0.0 | >= 0.80 |
| evidence-defect share | 0.0 | <= 0.20 |
| verify escapes | 0 | 0 |
| rework cost share | 0.0 | <= 0.20 |
| operator interventions | 0 | <= 1/wave |

delegation budget: 9/12 completed at authoring (75%); the 10th delegation is this report task in flight — surfaced at report time; no further lanes/reviews were spawned beyond this report task.

## Unresolved escalations
None.

payoff: serial
basis: single cohesive write surface (core BUILD + Go test + delete shell test) plus dependent docs/policy edits; ladder overhead not justified; work is genuinely serial
delegation_budget: 12
deadline_hours: 4
<!-- RECORD-COMPLETE -->
