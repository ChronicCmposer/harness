---
lane: w2-curl
wave: 2
attempt: 2
status: complete
assumptions: curl 8.14.1 is a source-only pin (sha256 f4619a1e2474c4bbfedc88a7c2191209c8334b48fa1f4e53fd584cc12e9120dd re-verified locally). The external BUILD compiles all pinned lib/**/*.c into a static cc_library named curl with no genrule, no prebuilt archive, and no build-time configure/make. The only generated input, lib/curl_config.h, was produced once with upstream configure outside the repo and committed under third_party/curl/overlay/; its feature probes (strerror_r, arc4random) were aligned from the glibc host to the hermetic aarch64-musl target. configure additionally used --without-libpsl and --without-librtmp so no undeclared external deps remain. The delivered workspace MODULE.bazel is not edited (wave 3 scope), so @curl is exercised only in a scratch copy outside the repo; wave 3 must add alias //third_party/curl:curl -> @curl//:curl.
confidence: high
started: 2026-12-07T06:55:00Z
finished: 2026-12-07T07:14:00Z
timestamp: 2026-12-07T07:14:00Z
---
## Evidence
- inbox: empty (drained at start and before done)
- pin: https://curl.se/download/curl-8.14.1.tar.xz sha256 f4619a1e2474c4bbfedc88a7c2191209c8334b48fa1f4e53fd584cc12e9120dd recomputed with sha256sum -> exit 0
- overlay capture: scratch configure (pinned option set + --without-libpsl --without-librtmp) -> exit 0; generated-header diff vs source showed exactly lib/curl_config.h; committed at third_party/curl/overlay/lib/curl_config.h
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl build --jobs=2 //third_party/curl:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-curl test --jobs=2 //third_party:verify_curl -> exit 0 (1/1 PASSED)
- grep: grep -rn genrule third_party/curl -> no matches, exit 1
- external scratch (MODULE wired only in /var/lib/opencode/.cache/harness-bazel/w2-curl-exttest-repo): bazel build --jobs=2 @curl//:curl -> exit 0, external/+curl+curl/libcurl.a is a current ar archive; //curl_linktest:curl_linktest (deps @curl//:curl, -static) -> exit 0, ELF 64-bit ARM aarch64 statically linked, runs and prints "curl: libcurl/8.14.1" (exit 0)
- disconfirming: @curl is NOT wired in the delivered workspace (MODULE.bazel is wave 3 scope), so the scratch link proof is outside the delivered tree. The committed curl_config.h is not byte-identical to a raw host configure run: HAVE_GLIBC_STRERROR_R was undefined, HAVE_POSIX_STRERROR_R defined, and HAVE_ARC4RANDOM undefined, to match the hermetic musl target (host configure probed glibc). configure was run with two added --without-libpsl/--without-librtmp options beyond the operator's literal list to keep the build dependency-free. wave 3 must confirm the alias wiring and the full image link.
- produced: third_party/curl/pin.json third_party/curl/curl-module-extension.bzl third_party/curl/BUILD.bazel third_party/curl/overlay/lib/curl_config.h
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
