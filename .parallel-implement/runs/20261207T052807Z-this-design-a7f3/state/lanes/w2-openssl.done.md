---
lane: w2-openssl
wave: 2
attempt: 1
status: complete
assumptions: OpenSSL 3.5.1 is built source-only with Configure linux-aarch64 no-shared no-tests no-apps no-docs no-legacy no-secure-memory; the hermetic llvm cc toolchain's musl headers/archives, crt objects, compiler-rt builtins, and the pinned kernel headers are the only target inputs; the generated external BUILD's genrule is the correct vehicle because OpenSSL generates configuration.h and 28 public headers; MODULE.bazel wiring and the in-repo alias are wave 3 scope.
confidence: high
started: 2026-12-07T05:28:00Z
finished: 2026-12-07T06:40:00Z
timestamp: 2026-12-07T06:40:00Z
---
## Evidence
- produced: third_party/openssl/pin.json
- produced: third_party/openssl/openssl-module-extension.bzl
- produced: third_party/openssl/BUILD.bazel
- inbox: empty (checked at start, after steps, and before completion)
- pin hash: `sha256sum openssl-3.5.1.tar.gz` = 529043b15cffa5f36077a4d0af83f3de399807181d607441d734196d889b641f (exit 0, matches pin.json)
- build: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl build --jobs=2 //third_party/openssl:all` -> exit 0 (0 rules; package exports pin.json + extension only, matching the no-alias contract)
- test: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl test --jobs=2 //third_party:verify_openssl` -> PASSED, exit 0
- external static build (scratch copy only, MODULE wired in the copy): `bazel build @openssl//:lib/libcrypto.a @openssl//:lib/libssl.a` -> exit 0; `file` = current ar archive, members = ELF 64-bit LSB relocatable ARM aarch64; 142 headers staged under generated/include/openssl
- link proof (scratch copy only): `bazel build //linktest:linktest` with `deps=["@openssl//:openssl"]` -> exit 0; `file` = ELF 64-bit LSB executable, ARM aarch64, statically linked
- sandbox proof: exact configure/make genrule ran successfully inside a Bazel linux-sandbox on a throwaway `//third_party/openssl/probe:build` package (exit 0), then the probe and its 53 MB tarball were deleted
- validation: `validate.py --lane <isolated run copy> w2-openssl <draft>` -> PASS, exit 0. On the live run dir the same check reports only peer `state/lanes/w2-bash.done.md` backticked `produced:` paths (outside this lane's globs); this lane's record itself has no findings.
- disconfirming: the delivered workspace does not wire `@openssl` (MODULE.bazel is wave 3 scope), so `@openssl//:openssl` cannot be built from the delivered tree until wave 3; the external build was proven only in an out-of-tree scratch copy. `//third_party/openssl:all` selects 0 rules because the in-repo package has no alias. Not exercised: macOS, Windows, non-aarch64, or a second toolchain; no shared library was built by design (no-shared).
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/openssl:all | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl build --jobs=2 //third_party/openssl:all` | 0 |
| //third_party:verify_openssl | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl test --jobs=2 //third_party:verify_openssl` | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
