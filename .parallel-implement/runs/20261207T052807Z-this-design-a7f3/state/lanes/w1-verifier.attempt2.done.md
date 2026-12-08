---
lane: w1-verifier
wave: 1
attempt: 2
status: complete
assumptions: the attempt-1 production change is accepted unchanged; this attempt re-verified it and introduced no new pins, injections, or shims
confidence: high
started: 2026-12-07T05:51:14Z
finished: 2026-12-07T05:51:55Z
timestamp: 2026-12-07T05:51:55Z
---
## Evidence
- produced: third_party/verifier.go, third_party/verifier_test.go
- disconfirming: did not exercise raw-file/patch extensions whose ctx.download_and_extract path carries a binary pin; did not mutate a pin with a non-string binary field (checkPin already rejects it)
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party:verifier_test | bazel --output_base=/tmp/harness-bazel-w1-verifier2 test //third_party:verifier_test | 0 |
| //third_party/... | bazel --output_base=/tmp/harness-bazel-w1-verifier2 test //third_party/... | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
| seam | production caller | behavioral test file:line | unreachable mutation | ignored-result/semantic mutation |
|---|---|---|---|---|
| executable-requirement | third_party/verifier.go:857 | third_party/verifier_test.go:240 | unreachable: change the condition to `fetch.method == "download" && pinHasBinary && false` and the binary-pin-without-executable test fails | ignored-result: drop `&& pinHasBinary` so non-binary downloads wrongly demand executable = True and the non-binary-accepts case fails |
<!-- RECORD-COMPLETE -->
