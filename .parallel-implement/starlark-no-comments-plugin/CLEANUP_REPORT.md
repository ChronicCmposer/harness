# Starlark Comment Cleanup Report

## Scope
Removed Starlark `#` comments from the exact target set of the lint gate:
`rg --files -g '*.bzl' -g 'BUILD.bazel' -g 'MODULE.bazel'` (75 files).

A string-aware approach was used: the gate's own parser binary
(`bazel-bin/tools/lint/starlark/no_comments_/no_comments`) was run per file,
and only the column reported by the parser was truncated to end-of-line.
Thus `#` inside string literals/docstrings/URLs was never touched.

## Files cleaned
All 75 files in the target set were processed. 412 comments were removed in
total. 26 files had zero comments and were left byte-identical.

Files with comments removed (count):

- BUILD.bazel: 2
- MODULE.bazel: 6
- core/BUILD.bazel: 56
- platforms/BUILD.bazel: 4
- plugins/opencode/magic-context/BUILD.bazel: 18
- third_party/BUILD.bazel: 3
- third_party/bash/BUILD.bazel: 6
- third_party/bash/bash-module-extension.bzl: 4
- third_party/bazelisk/BUILD.bazel: 8
- third_party/busybox/BUILD.bazel: 25
- third_party/busybox/busybox-module-extension.bzl: 17
- third_party/ca-certificates/BUILD.bazel: 16
- third_party/ca-certificates/ca-certificates-module-extension.bzl: 4
- third_party/cpython/BUILD.bazel: 20
- third_party/cpython/cpython-module-extension.bzl: 15
- third_party/curl/BUILD.bazel: 9
- third_party/curl/curl-module-extension.bzl: 6
- third_party/deepseek-harness/BUILD.bazel: 6
- third_party/expat/BUILD.bazel: 8
- third_party/expat/expat-module-extension.bzl: 7
- third_party/file/BUILD.bazel: 15
- third_party/git/BUILD.bazel: 9
- third_party/git/git-module-extension.bzl: 4
- third_party/glibc-userland/BUILD.bazel: 3
- third_party/glibc-userland/glibc-userland-module-extension.bzl: 5
- third_party/jq/BUILD.bazel: 15
- third_party/jq/jq-module-extension.bzl: 4
- third_party/licenses/BUILD.bazel: 2
- third_party/magic-context-model/BUILD.bazel: 3
- third_party/nativelink/BUILD.bazel: 6
- third_party/onnxruntime-node/BUILD.bazel: 3
- third_party/opencode-magic-context/BUILD.bazel: 6
- third_party/opencode-magic-context/opencode-magic-context-module-extension.bzl: 2
- third_party/opencode/BUILD.bazel: 6
- third_party/openssh-client/BUILD.bazel: 13
- third_party/openssh-client/openssh-client-module-extension.bzl: 10
- third_party/openssl/BUILD.bazel: 13
- third_party/openssl/openssl-module-extension.bzl: 12
- third_party/starlark-go/BUILD.bazel: 11
- third_party/template/BUILD.bazel: 3
- third_party/yq/BUILD.bazel: 3
- third_party/zlib/BUILD.bazel: 7
- third_party/zlib/zlib-module-extension.bzl: 3
- toolchains/BUILD.bazel: 14

## Tool-directive comments removed
None. A pre-scan for `# buildifier:`, `# gazelle:`, `# keep`, `# nolint`,
`# noqa` found no matches.

## Verification (exit codes)
1. Per-file `no_comments` loop over all 75 files: every file exits 0.
2. `bazel test //tools/lint:no_comments --nocache_test_results ...` -> exit 0 (PASSED).
3. `bazel build //... ...` -> exit 0.
4. `bazel test //third_party/... //core/... //tools/... --nocache_test_results ...` -> exit 0 (33/33 pass).
5. `bazel run //tools:verify ...` -> exit 0 (33/33 pass).

## Files not cleaned cleanly
None. No file produced an exit-2 (parse error) or unparsable diagnostic.

## Semantics
Only real comments (and lines left blank/whitespace-only as a result) were
removed. Bazel ignores comments, so rule behavior is unchanged. The lint tool,
its tests, and the gate configuration were not modified.
