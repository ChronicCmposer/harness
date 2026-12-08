---
lane: w2-openssl
wave: 2
attempt: 2
status: complete
assumptions: OpenSSL 3.5.1 is source-only. The generated external BUILD is a real static cc_library compiled from the 1083 .c translation units that OpenSSL's own linux-aarch64 no-shared no-tests no-apps no-docs no-legacy no-secure-memory no-asm build placed in libcrypto.a/libssl.a. All Configure/make-generated headers and the ten generated .c files are committed under overlay/ and installed at their overlay/-relative paths; no genrule, Configure, make, or prebuilt archive runs at build time. MODULE.bazel wiring and the in-repo alias remain wave 3 scope.
confidence: high
started: 2026-12-07T07:00:00Z
finished: 2026-12-07T07:16:00Z
timestamp: 2026-12-07T07:16:00Z
---
## Evidence
- inbox: empty
- produced: third_party/openssl/pin.json, third_party/openssl/openssl-module-extension.bzl, third_party/openssl/BUILD.bazel, third_party/openssl/overlay/crypto/buildinf.h, third_party/openssl/overlay/crypto/params_idx.c, third_party/openssl/overlay/include/crypto/bn_conf.h, third_party/openssl/overlay/include/crypto/dso_conf.h, third_party/openssl/overlay/include/internal/param_names.h, third_party/openssl/overlay/include/openssl/asn1.h, third_party/openssl/overlay/include/openssl/asn1t.h, third_party/openssl/overlay/include/openssl/bio.h, third_party/openssl/overlay/include/openssl/cmp.h, third_party/openssl/overlay/include/openssl/cms.h, third_party/openssl/overlay/include/openssl/comp.h, third_party/openssl/overlay/include/openssl/conf.h, third_party/openssl/overlay/include/openssl/configuration.h, third_party/openssl/overlay/include/openssl/core_names.h, third_party/openssl/overlay/include/openssl/crmf.h, third_party/openssl/overlay/include/openssl/crypto.h, third_party/openssl/overlay/include/openssl/ct.h, third_party/openssl/overlay/include/openssl/err.h, third_party/openssl/overlay/include/openssl/ess.h, third_party/openssl/overlay/include/openssl/fipskey.h, third_party/openssl/overlay/include/openssl/lhash.h, third_party/openssl/overlay/include/openssl/ocsp.h, third_party/openssl/overlay/include/openssl/opensslconf.h, third_party/openssl/overlay/include/openssl/opensslv.h, third_party/openssl/overlay/include/openssl/pkcs12.h, third_party/openssl/overlay/include/openssl/pkcs7.h, third_party/openssl/overlay/include/openssl/safestack.h, third_party/openssl/overlay/include/openssl/srp.h, third_party/openssl/overlay/include/openssl/ssl.h, third_party/openssl/overlay/include/openssl/ui.h, third_party/openssl/overlay/include/openssl/x509.h, third_party/openssl/overlay/include/openssl/x509_acert.h, third_party/openssl/overlay/include/openssl/x509_vfy.h, third_party/openssl/overlay/include/openssl/x509v3.h, third_party/openssl/overlay/providers/common/der/der_digests_gen.c, third_party/openssl/overlay/providers/common/der/der_dsa_gen.c, third_party/openssl/overlay/providers/common/der/der_ec_gen.c, third_party/openssl/overlay/providers/common/der/der_ecx_gen.c, third_party/openssl/overlay/providers/common/der/der_ml_dsa_gen.c, third_party/openssl/overlay/providers/common/der/der_rsa_gen.c, third_party/openssl/overlay/providers/common/der/der_slh_dsa_gen.c, third_party/openssl/overlay/providers/common/der/der_sm2_gen.c, third_party/openssl/overlay/providers/common/der/der_wrap_gen.c, third_party/openssl/overlay/providers/common/include/prov/der_digests.h, third_party/openssl/overlay/providers/common/include/prov/der_dsa.h, third_party/openssl/overlay/providers/common/include/prov/der_ec.h, third_party/openssl/overlay/providers/common/include/prov/der_ecx.h, third_party/openssl/overlay/providers/common/include/prov/der_ml_dsa.h, third_party/openssl/overlay/providers/common/include/prov/der_rsa.h, third_party/openssl/overlay/providers/common/include/prov/der_slh_dsa.h, third_party/openssl/overlay/providers/common/include/prov/der_sm2.h, third_party/openssl/overlay/providers/common/include/prov/der_wrap.h
- pin hash: sha256 of openssl-3.5.1.tar.gz = 529043b15cffa5f36077a4d0af83f3de399807181d607441d734196d889b641f (matches pin.json, exit 0)
- Configure: hermetic clang 23 for linux-aarch64/musl, `./Configure linux-aarch64 no-shared no-tests no-apps no-docs no-legacy no-secure-memory no-asm` -> exit 0
- scratch make: `make -j4 build_libs` -> exit 0; libcrypto.a 989 objects, libssl.a 94 objects
- overlay provenance: diff of built vs pristine tree -> 41 generated headers + crypto/buildinf.h + 10 generated .c; opensslconf.h also committed (42 headers total)
- source derivation: parsed Makefile object rules for libcrypto.a/libssl.a -> 1083 unique .c files, 0 assembly, no test/app sources
- grep: `grep -rn genrule third_party/openssl` -> no output
- build: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl build --jobs=2 //third_party/openssl:all` -> exit 0
- test: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl test --jobs=2 //third_party:verify_openssl` -> PASSED, exit 0
- forced test re-run: `... test --jobs=2 --nocache_test_results //third_party:verify_openssl` -> PASSED, exit 0
- scratch external build (MODULE-wired copy only): `bazel --output_base=.../w2-openssl-exttest2 build --jobs=2 @openssl//:openssl` -> exit 0 (1085 actions), bazel-bin/external/+openssl+openssl/libopenssl.a
- archive proof: `file libopenssl.a` = "current ar archive"; `llvm-ar t` = 1083 members; extracted member = "ELF 64-bit LSB relocatable, ARM aarch64"
- link proof: `bazel --output_base=.../w2-openssl-exttest2 build --jobs=2 //linktest:linktest` -> exit 0; `file linktest` = "ELF 64-bit LSB executable, ARM aarch64 ... statically linked"; executing it -> exit 0; `llvm-nm` shows SSL_CTX_new and OpenSSL_version_num
- disconfirming: the main repo MODULE.bazel is not wired (wave 3 scope), so @openssl//:openssl is proven only in the scratch MODULE-wired copy; //third_party/openssl:all selects the in-repo overlay filegroup. The external cc_library was not built from the delivered workspace itself. Not exercised: macOS, Windows, non-aarch64, shared libraries (no-shared by design).
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/openssl:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl build --jobs=2 //third_party/openssl:all | 0 |
| //third_party:verify_openssl | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl test --jobs=2 --nocache_test_results //third_party:verify_openssl | 0 |
| @openssl//:openssl (scratch MODULE-wired copy) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl-exttest2 build --jobs=2 @openssl//:openssl | 0 |
| //linktest:linktest (scratch MODULE-wired copy) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-openssl-exttest2 build --jobs=2 //linktest:linktest | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
