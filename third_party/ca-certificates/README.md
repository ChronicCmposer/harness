# ca-certificates

Pinned copy of Mozilla's NSS `certdata.txt` (the root store that ships with
Firefox) plus a Go converter that emits a trust-filtered PEM bundle for the
image's `/etc/ssl/certs/ca-certificates.crt`.

## Pin

`pin.json` is the single source of truth. It pins the raw file at the frozen
gecko-dev commit `bc977a80f4fcf465681209d431c9dfe549f224cf`:

- upstream:
  `https://raw.githubusercontent.com/mozilla/gecko-dev/bc977a80f4fcf465681209d431c9dfe549f224cf/security/nss/lib/ckfw/builtins/certdata.txt`
- asset: `certdata.txt`
- sha256: `579f336ace2e5717b8ecc06002ce0cce96f70623d188e1999c34b0f77696d3e9`

This is a raw file pin, not a source tarball, so it sets neither `source_only`
nor `strip_prefix`, and it sets no `binary`/executable bit. `binary_sha256`
equals `sha256` to satisfy the shared pin schema.

## Trust filter

`convert.go` parses the `CKO_CERTIFICATE` and `CKO_NSS_TRUST` objects and joins
them on their `CKA_ISSUER` + `CKA_SERIAL_NUMBER` bytes. A certificate is written
as an X.509 PEM block only when **all** of these hold:

1. A matching trust object exists and `CKA_TRUST_SERVER_AUTH` is
   `CKT_NSS_TRUSTED_DELEGATOR`. `CKT_NSS_NOT_TRUSTED` and
   `CKT_NSS_MUST_VERIFY_TRUST` are excluded, so explicitly distrusted roots and
   email-only / code-signing-only roots do not enter the TLS server store.
2. The certificate has no `CKA_NSS_SERVER_DISTRUST_AFTER` date; such a cert is
   marked as no longer valid for server authentication.
3. The certificate parses as X.509 and `BasicConstraints` asserts `CA:TRUE`;
   non-CA leaf entries are dropped.

Output is pure, concatenated PEM (`BEGIN/END CERTIFICATE`) blocks.

## Build and test

```
bazel build //third_party/ca-certificates:all
bazel test //third_party/ca-certificates:convert_test
bazel test //third_party:verify_ca_certificates
```

`convert.bzl` defines the `certificate_bundle` rule: it declares an output file
named after the target, runs the converter with the source and output paths as
arguments, and returns that file in `DefaultInfo`. The rule is tagged `manual`
on the bundle target so wildcard builds stay green before wave 3.

`//third_party/ca-certificates:convert_test` builds small certificates at test
time and renders them into an inline certdata fixture covering an included
trusted CA, an explicitly distrusted CA, an email-only CA, a non-CA leaf, and a
server-distrust-after CA.

## Wave 3 wiring

The module extension `ca-certificates-module-extension.bzl` downloads the pinned
file and generates an external repository whose BUILD exposes:

```
@ca_certificates//:certdata.txt
```

Wave 3 adds the `MODULE.bazel` `use_extension`/`use_repo` wiring and the in-repo
alias. The custom `certificate_bundle` rule defined in `convert.bzl` builds
`//third_party/ca-certificates:ca-certificates.crt` from
`@ca_certificates//:certdata.txt` by running the local `convert` binary as a
build action. It is tagged `manual`, so it is **not exercised until wave 3**
wires the external repo. After wiring, build it explicitly with:

```
bazel build //third_party/ca-certificates:ca-certificates.crt
```
