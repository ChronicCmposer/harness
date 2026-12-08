---
lane: w2-ca
wave: 2
attempt: 1
status: complete
assumptions: certdata.txt is pinned as a raw file at the frozen gecko-dev commit bc977a80f4fcf465681209d431c9dfe549f224cf with binary_sha256 equal to sha256 and no source_only/binary/strip_prefix; the Go converter includes only CA:TRUE certificates whose trust object says CKT_NSS_TRUSTED_DELEGATOR for server auth and that carry no server-distrust-after date; the genrule consuming @ca_certificates//:certdata.txt stays manual and wave 3 owns MODULE.bazel wiring and the in-repo alias.
confidence: high
started: 2026-12-07T06:40:00Z
finished: 2026-12-07T06:53:00Z
timestamp: 2026-12-07T06:53:00Z
---
## Evidence
- produced: third_party/ca-certificates/pin.json, third_party/ca-certificates/ca-certificates-module-extension.bzl, third_party/ca-certificates/BUILD.bazel, third_party/ca-certificates/convert.go, third_party/ca-certificates/convert_test.go, third_party/ca-certificates/README.md
- inbox: empty (checked at start, after steps, and before completion)
- pin hash: downloaded certdata.txt sha256 = 579f336ace2e5717b8ecc06002ce0cce96f70623d188e1999c34b0f77696d3e9 (exit 0, matches pin.json sha256 and binary_sha256)
- build: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca build --jobs=2 //third_party/ca-certificates:all` -> exit 0
- test: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party/ca-certificates:convert_test` -> PASSED, exit 0 (also PASSED with --nocache_test_results, exit 0)
- verifier: `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party:verify_ca_certificates` -> PASSED, exit 0
- manual run (host-built from the delivered source, on the real downloaded file): `go build -o scratch/convert-host convert.go` exit 0; `scratch/convert-host scratch/certdata.txt scratch/ca-certificates.host.crt` exit 0; 177 CKO_CERTIFICATE in, 134 BEGIN CERTIFICATE out; first line `-----BEGIN CERTIFICATE-----`, last line `-----END CERTIFICATE-----`; openssl subjects = 134; DigiNotar subject count 0; ISRG Root X1 present.
- unit test coverage: inline certdata fixture covers trusted CA included, explicitly distrusted CA excluded, email-only CA excluded, non-CA leaf excluded, and server-distrust-after CA excluded; malformed input without BEGINDATA rejected.
- disconfirming: the Bazel target-config converter links against /lib/ld-musl-aarch64.so.1 and is not host-runnable outside Bazel's sandbox, so the manual proof used the host Go toolchain on the same source; the genrule over @ca_certificates//:certdata.txt is tagged manual and is NOT exercised until wave 3 wires the external repository.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/ca-certificates:all | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca build --jobs=2 //third_party/ca-certificates:all` | 0 |
| //third_party/ca-certificates:convert_test | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party/ca-certificates:convert_test` | 0 |
| //third_party:verify_ca_certificates | `bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party:verify_ca_certificates` | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
