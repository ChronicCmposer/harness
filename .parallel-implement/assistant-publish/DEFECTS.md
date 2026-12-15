# Defects — assistant-publish

| ID | Severity | Defect | Status |
|----|----------|--------|--------|
| D1 | High | Design specified `load("//rules:publish.bzl", "publish")`, `Label("//rules/publish.go")`, and that `rules/BUILD.bazel` must not exist. Bazel rejects `//rules:...` because `rules/` is not a package without a BUILD file. In addition, `Label("//rules/publish.go")` is parsed as package `rules/publish.go`, target `publish.go` (missing colon), not `//rules:publish.go`. | Fixed (minimal correction): kept `rules/BUILD.bazel` absent and changed the two labels to `//:rules/publish.bzl` and `Label("//:rules/publish.go")`, treating `rules/` as part of the root package. |
