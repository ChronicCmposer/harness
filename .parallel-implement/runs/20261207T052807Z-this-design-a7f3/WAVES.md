# Waves — 20261207T052807Z-this-design-a7f3

Dependency stages, not plan phases.

## Wave 1 — foundation
depends-on: -
consumes: -
verify: build,test

| lane | owner | globs |
|------|-------|-------|
| w1-verifier | coder | third_party/verifier.go;third_party/verifier_ast.go;third_party/verifier_test.go;third_party/BUILD.bazel |
| w1-toolchain | coder | MODULE.bazel;.bazelrc;platforms/BUILD.bazel;toolchains/BUILD.bazel;toolchains/smoke.c |

## Wave 2 — third-party packages
depends-on: 1
consumes: third_party/verifier.go
verify: test

| lane | owner | globs |
|------|-------|-------|
| w2-git | coder | third_party/git/** |
| w2-bash | coder | third_party/bash/** |
| w2-zlib | coder | third_party/zlib/** |
| w2-openssl | coder | third_party/openssl/** |
| w2-curl | coder | third_party/curl/** |
| w2-expat | coder | third_party/expat/** |
| w2-ca | coder | third_party/ca-certificates/** |
| w2-busybox | coder | third_party/busybox/** |

## Wave 3 — wire and build deps
depends-on: 1,2
consumes: third_party/git/pin.json,third_party/bash/pin.json,third_party/zlib/pin.json,third_party/openssl/pin.json,third_party/curl/pin.json,third_party/expat/pin.json,third_party/ca-certificates/pin.json,third_party/busybox/pin.json
verify: build,test

| lane | owner | globs |
|------|-------|-------|
| w3-module | coder | MODULE.bazel;third_party/git/BUILD.bazel;third_party/bash/BUILD.bazel;third_party/zlib/BUILD.bazel;third_party/openssl/BUILD.bazel;third_party/curl/BUILD.bazel;third_party/expat/BUILD.bazel;third_party/ca-certificates/BUILD.bazel;third_party/busybox/BUILD.bazel |

## Wave 4 — images
depends-on: 1,2,3
consumes: third_party/git/BUILD.bazel,third_party/bash/BUILD.bazel,third_party/busybox/BUILD.bazel,third_party/ca-certificates/BUILD.bazel
verify: build,test

| lane | owner | globs |
|------|-------|-------|
| w4-core | coder | core/BUILD.bazel;core/opencode_entrypoint.c;core/harness_entrypoint.c |

## Terminal stage (reserved)
`verify` runs the full build-policy [verify] table after the last numbered wave.
