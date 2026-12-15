# Defects / observations

| ID | Severity | Category | Description | Evidence | Remediation / fix | Status |
|---|---|---|---|---|---|---|
| D-A | Low | Structure | Two separate package-`main` source sets (`no_comments*.go` and `runner*.go`) now live in one Bazel package/directory (`tools/lint/starlark/`). Expected for this reorg; harmless because they compile as distinct targets with disjoint `srcs`. | `tools/lint/starlark/BUILD.bazel` defines `no_comments`/`no_comments_test` and `lint_test_runner`/`lint_test_runner_test`; `bazel build //...` and `bazel test //tools/...` pass. | None required — targets are target-scoped and do not share sources. | Accepted |
| D-B | Info | Naming | Target name `lint_test_runner` does not match its renamed source file `runner.go` (the name was required to stay `lint_test_runner`). | `tools/lint/starlark/BUILD.bazel` `go_binary(name = "lint_test_runner", srcs = ["runner.go", ...])`. | Intentional per task spec; no change. | Accepted |
| D-C | Info | Discovery | Discovered file count changed 75 → 74. | The removed `tools/lint/testrunner/BUILD.bazel` was previously itself discovered and linted; after reorganization map has 74 entries matching 74 on-disk files. | Expected consequence of consolidation. | Accepted (Info) |
| D11 | — | Pre-existing | `starlark-lint-go-runner`: read/parse diagnostics defect. | Pre-existing, outside this reorg. | Not addressed here. | Pre-existing / Open |
| D12 | — | Pre-existing | `starlark-lint-go-runner`: empty-manifest fail-open defect. | Pre-existing, outside this reorg. | Not addressed here. | Pre-existing / Open |

No new defects were introduced by the reorganization. All verification gates
(build, test, verify, gofmt, discovery map==disk, gate action/manifest/verdict
integrity, and the negative test) passed.
