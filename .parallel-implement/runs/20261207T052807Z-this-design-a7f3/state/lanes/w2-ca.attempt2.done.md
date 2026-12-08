---
lane: w2-ca
wave: 2
attempt: 2
status: complete
assumptions: certdata.txt remains pinned as a raw file at the frozen gecko-dev commit bc977a80f4fcf465681209d431c9dfe549f224cf with binary_sha256 equal to sha256; the forbidden genrule is replaced by the certificate_bundle rule in convert.bzl, which declares an output named ctx.label.name, runs the converter as a build action, and returns it through DefaultInfo; the bundle target keeps the manual tag so wildcard builds stay green until wave 3 wires @ca_certificates and adds the alias; no MODULE.bazel wiring is performed in this lane.
confidence: high
started: 2026-12-07T07:00:00Z
finished: 2026-12-07T07:24:00Z
timestamp: 2026-12-07T07:24:00Z
---
## Evidence
- inbox: empty (drained at start and immediately before completion)
- produced: third_party/ca-certificates/pin.json third_party/ca-certificates/ca-certificates-module-extension.bzl third_party/ca-certificates/BUILD.bazel third_party/ca-certificates/convert.go third_party/ca-certificates/convert_test.go third_party/ca-certificates/convert.bzl third_party/ca-certificates/README.md
- grep: grep -rn genrule third_party/ca-certificates -> no matches, exit 1
- build: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca build --jobs=2 //third_party/ca-certificates:all -> exit 0
- test: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party/ca-certificates:convert_test -> PASSED, exit 0
- verifier: bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party:verify_ca_certificates -> PASSED, exit 0
- scratch proof: copied convert.bzl, the pinned certdata.txt, and a host-built converter into /var/lib/opencode/.cache/harness-bazel/w2-ca-scratch-rule with local MODULE.bazel and BUILD.bazel; bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca-scratch-rule-output build //:ca-certificates.crt -> exit 0; output is 201153 bytes with first line -----BEGIN CERTIFICATE-----, last line -----END CERTIFICATE-----, and 134 BEGIN CERTIFICATE blocks.
- rule detail: the implementation uses tools = [ctx.attr.tool[DefaultInfo].files_to_run] because Bazel 9.3.3 rejects a raw Target in ctx.actions.run(tools=...); the output label remains //third_party/ca-certificates:ca-certificates.crt.
- disconfirming: @ca_certificates is not wired in the delivered workspace (wave 3 scope), so the bundle target is manual and was proven only in the scratch MODULE-wired copy; the scratch tool is a host-built converter wrapper, not the target-config Go binary.
## Self-audit
- ef-commands: 0 executed, 0 pass
- mutations: 0 declared, 0 killed
- shims: none
## Affected build targets
| target | command | exit |
|---|---|---|
| //third_party/ca-certificates:all | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca build --jobs=2 //third_party/ca-certificates:all | 0 |
| //third_party/ca-certificates:convert_test | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party/ca-certificates:convert_test | 0 |
| //third_party:verify_ca_certificates | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca test --jobs=2 //third_party:verify_ca_certificates | 0 |
| //:ca-certificates.crt (scratch) | bazel --output_base=/var/lib/opencode/.cache/harness-bazel/w2-ca-scratch-rule-output build //:ca-certificates.crt | 0 |
## Pins & injections
none
## Mutation evidence
none
## Production seams
none
<!-- RECORD-COMPLETE -->
