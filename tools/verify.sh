#!/usr/bin/env bash
set -euo pipefail

repo_root="$(git rev-parse --show-toplevel)"
cd "$repo_root"

bazel build //:harness
bazel test //core:hello_test
bazel test //third_party/...
bazel build //third_party/opencode:opencode
bazel build //third_party/deepseek-harness:deepseek-harness
bazel build //third_party/nativelink:nativelink
bazel build //third_party/starlark-go:starlark-go
bazel build //third_party/cpython:cpython
bazel build //third_party/cpython:check
bazel build //third_party/busybox:busybox
bazel build //third_party/busybox:configs
bazel build //third_party/bazelisk:bazelisk
