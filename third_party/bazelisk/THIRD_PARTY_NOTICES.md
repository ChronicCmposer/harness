# Third-party notices: Bazelisk v1.31.0

This package pins the prebuilt [Bazelisk v1.31.0](https://github.com/bazelbuild/bazelisk/releases/tag/v1.31.0)
release executables. Bazelisk itself is licensed under the Apache License,
Version 2.0 (see `LICENSE`).

## Go modules embedded in Bazelisk

These modules are compiled into the Bazelisk binary per its `go.mod` at
`v1.31.0`:

| Module | Version | License |
| --- | --- | --- |
| `github.com/gofrs/flock` | v0.13.0 | BSD-3-Clause |
| `github.com/hashicorp/go-version` | v1.9.0 | MPL-2.0 |
| `github.com/mitchellh/go-homedir` | v1.1.0 | MIT |
| `github.com/bgentry/go-netrc` | v0.0.0-20140422174119-9fd32a8b3d3d | MIT |
| `golang.org/x/crypto` | v0.47.0 | BSD-3-Clause |
| `golang.org/x/term` | v0.47.0 | BSD-3-Clause |
| `golang.org/x/sys` | v0.49.0 | BSD-3-Clause |

License identifiers follow each module's own `LICENSE` file. `hashicorp/go-version`
is MPL-2.0 and its source is available at the pinned version; upstream Bazelisk
is the authority for the complete, authoritative dependency set and license
texts.

## The Bazel binary

Bazelisk downloads a Bazel release binary at runtime according to
`.bazelversion` (this repository pins Bazel 9.3.3). That Bazel binary is
separately licensed under Apache-2.0 and is **not** vendored in this package.
