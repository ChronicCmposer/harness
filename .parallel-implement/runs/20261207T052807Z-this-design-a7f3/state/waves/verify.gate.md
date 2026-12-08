---
stage: verify
status: passed
commit: working-tree
tag: none
artifact_sha256: 65cde2e750e9a4be00f91113e4ec9a44464e06f22e2b264ce1082820ba31aa24
artifact_target: //core:opencode_tarball
verify_sha256: 65cde2e750e9a4be00f91113e4ec9a44464e06f22e2b264ce1082820ba31aa24
timestamp: 2026-12-07T08:47:53Z
---
## Commands
| command | exit |
|---|---|
| bazel build --jobs=4 //... | 0 |
| bazel test --jobs=4 //third_party/... | 0 |
| ./tools/verify.sh | 0 |

## EF re-execution
| item | command | exit | result |
|---|---|---|---|

<!-- RECORD-COMPLETE -->
