---
stage: verify
status: passed
timestamp: 2026-12-09T23:15:41Z
commit: e4b274c91b41375c2d488682aae595ea9bb01d17
tag: none
artifact_sha256: e8b74907471e992cad3a197a2a6735484a61ca43e9cc4b35ade589e2d52b3f2e
artifact_target: //core:opencode_tarball
verify_sha256: e8b74907471e992cad3a197a2a6735484a61ca43e9cc4b35ade589e2d52b3f2e
failures: run-caused=0 baseline=0
---
## Commands
| key | command | exit |
|---|---|---|
| build | bazel build //... --jobs=4 | 0 |
| test | bazel test //third_party/... //core/... --jobs=4 | 0 |
| verify | ./tools/verify.sh | 0 |
## Artifact
- target: //core:opencode_tarball
- path: bazel-bin/core/opencode_tarball/tarball.tar
- sha256: e8b74907471e992cad3a197a2a6735484a61ca43e9cc4b35ade589e2d52b3f2e
- commit: e4b274c91b41375c2d488682aae595ea9bb01d17
## EF evidence
none — non-qualifying run.
## Classification
baseline: green; run-caused=0 baseline=0.
verification_debt: none (host linux/aarch64 matches target)
<!-- RECORD-COMPLETE -->
