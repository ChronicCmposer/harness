---
lane: w2-curl
wave: 2
attempt: 1
status: complete
assumptions: curl 8.14.1 is a source-only pin (sha256 verified locally). The generated external BUILD builds a self-contained static libcurl.a with a configure/make genrule wrapped by cc_import, intentionally `--without-ssl --without-zlib` so the external repo has no cross-package deps before wave 3 wires @openssl/@zlib. Wave 3 must re-render (or extend) the overlay with --with-openssl/--with-zlib and pass the hermetic toolchain's CC to make the archive musl-clean; the genrule uses host gcc only for recipe validation. The genrule is `local = 1` because configure/make need a writable source tree and host build tools.
confidence: high
started: 2026-12-07T06:20:00Z
finished: 2026-12-07T06:29:00Z
timestamp: 2026-12-07T06:29:00Z
---
## Evidence
- inbox: empty (drained at start, after steps, before done)
- pin: https://curl.se/download/curl-8.14.1.tar.xz sha256 f4619a1e2474c4bbfedc88a7c2191209c8334b48fa1f4e53fd584cc12e9120dd recomputed with sha256sum -> exit 0
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl build --jobs=2 //third_party/curl:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl test --jobs=2 //third_party:verify_curl -> exit 0 (1/1 PASSED)
- recipe: manual scratch ./configure --disable-shared --enable-static --without-ssl --without-zlib ... plus make -j2 -> exit 0; lib/.libs/libcurl.a is a current ar archive (179 members, 1.2 MB)
- produced: third_party/curl/pin.json third_party/curl/curl-module-extension.bzl third_party/curl/BUILD.bazel
- disconfirming: the external repo @curl//:curl was NOT built or exercised because wave 3 wiring of MODULE.bazel does not exist yet; only the in-repo package and the verifier test ran. The manual configure/make proof used the host aarch64 gcc, not the hermetic musl toolchain, so the archive is not yet proven musl-clean or cross-compiled. The packet's `--jobs` before `build` form is invalid (`Unknown startup option`, exit 2); the valid command-option form was used.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/curl:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl build --jobs=2 //third_party/curl:all | 0 |
| //third_party:verify_curl | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl test --jobs=2 //third_party:verify_curl | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
