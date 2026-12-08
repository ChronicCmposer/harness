---
lane: w3-module
wave: 3
attempt: 2
status: complete
assumptions: All wave-2 module extensions are correct and their pins verified by their own lanes; w3 only wires them in MODULE.bazel and exposes public aliases. The git REG_STARTEND musl failure from attempt 1 was fixed outside this lane's globs by w2-git attempt 3 in third_party/git/git-module-extension.bzl, so no lane-glob edit was needed. The shared output base /var/lib/opencode/.cache/harness-bazel/w3-module already held the fixed git build. ca-certificates is wired via certdata(name="ca_certificates") because its extension exposes certdata, not archive; busybox's alias was already present.
confidence: high
started: 2026-12-07T08:17:00Z
finished: 2026-12-07T08:27:00Z
timestamp: 2026-12-07T08:27:00Z
---
## Evidence
- inbox: empty (drained; read the git-musl-regstartend answer with disposition done, no reply written to an answer)
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module build --jobs=4 //... -> exit 0 (41 targets, 24 action cache hit)
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module build --jobs=4 //third_party/ca-certificates:ca-certificates.crt -> exit 0 (up-to-date, bazel-bin/third_party/ca-certificates/ca-certificates.crt)
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module test --jobs=4 //third_party/... -> exit 0 (Executed 0 out of 18 tests: 18 tests pass, all cached)
- static git: file bazel-bin/external/+git+git/git -> "ELF 64-bit LSB executable, ARM aarch64, version 1 (SYSV), statically linked"; readelf -d -> "There is no dynamic section in this file."; ldd -> "not a dynamic executable"; ./git --version -> "git version 2.56.1", exit 0
- static bash: file bazel-bin/external/+bash+bash/bash -> "ELF 64-bit LSB executable, ARM aarch64 ... statically linked"; readelf -d -> "There is no dynamic section in this file."; ldd -> "not a dynamic executable"; ./bash --version -> "GNU bash, version 5.3.20(1)-release (aarch64-unknown-linux-gnu)", exit 0
- static busybox: file bazel-bin/external/+busybox+busybox/busybox -> "ELF 64-bit LSB executable, ARM aarch64 ... statically linked"; readelf -d -> "There is no dynamic section in this file."; ldd -> "not a dynamic executable"; ./busybox --list -> 404 applets, grep -x sh -> exit 1 (absent)
- curl TLS: third_party/curl/overlay/lib/curl_config.h:411 "#define HAVE_LIBSSL 1", :885 "#define USE_OPENSSL 1"; ar t bazel-bin/external/+curl+curl/libcurl.a -> openssl.pic.o, vtls.pic.o, vtls_scache.pic.o, vtls_spack.pic.o; nm -> T Curl_ssl_init / T Curl_ssl_init_certinfo, U OPENSSL_init_ssl / U SSL_connect; full //... build linked the archive, exit 0
- produced: MODULE.bazel third_party/git/BUILD.bazel third_party/bash/BUILD.bazel third_party/zlib/BUILD.bazel third_party/openssl/BUILD.bazel third_party/curl/BUILD.bazel third_party/expat/BUILD.bazel third_party/ca-certificates/BUILD.bazel third_party/busybox/BUILD.bazel
- disconfirming: none; all three gate commands exited 0 on the real wired repo, and the four binaries/archive were inspected from bazel-bin outputs, not a scratch tree.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //... | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module build --jobs=4 //... | 0 |
| //third_party/ca-certificates:ca-certificates.crt | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module build --jobs=4 //third_party/ca-certificates:ca-certificates.crt | 0 |
| //third_party/... | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w3-module test --jobs=4 //third_party/... | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
