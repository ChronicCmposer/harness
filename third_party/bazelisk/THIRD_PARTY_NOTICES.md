# Third-party notices: Bazelisk

This package pins the prebuilt [Bazelisk](https://github.com/bazelbuild/bazelisk)
release executables. The pinned version and artifact URLs are recorded in
`pin.json`. Bazelisk itself is licensed under the Apache License, Version 2.0
(see `LICENSE`).

## Go modules embedded in Bazelisk

These modules are compiled into the Bazelisk binary per its `go.mod` at the
pinned Bazelisk version; upstream is authoritative for the exact module
versions:

| Module | License |
| --- | --- |
| `github.com/gofrs/flock` | BSD-3-Clause |
| `github.com/hashicorp/go-version` | MPL-2.0 |
| `github.com/mitchellh/go-homedir` | MIT |
| `github.com/bgentry/go-netrc` | MIT |
| `golang.org/x/crypto` | BSD-3-Clause |
| `golang.org/x/term` | BSD-3-Clause |
| `golang.org/x/sys` | BSD-3-Clause |

License identifiers follow each module's own `LICENSE` file. `hashicorp/go-version`
is MPL-2.0 and its source is available at the pinned version; upstream Bazelisk
is the authority for the complete, authoritative dependency set and license
texts.

## The Bazel binary

Bazelisk downloads a Bazel release binary at runtime according to
`.bazelversion`. That Bazel binary is separately licensed under Apache-2.0 and
is **not** vendored in this package.
