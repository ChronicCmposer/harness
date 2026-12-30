# direnv

Pinned [direnv/direnv](https://github.com/direnv/direnv) (MIT), shipped as the
official `direnv.linux-arm64` static release asset recorded in `pin.json`.

## Why a prebuilt binary (Pattern B)

The preferred approach is a source-vendored `go_binary` built with the pinned
Go SDK. direnv pulls in its own transitive Go module graph. Reproducing that
graph with `go_repository` stanzas would add modules and their checksums to
`MODULE.bazel`/`MODULE.bazel.lock` for a single small CLI. This is the same
trade-off `third_party/nativelink` already makes: pin a release asset, verify
its sha256, and expose a `native_binary`.

The pinned asset is Go's static build (CGO disabled), so it has no dynamic
section and runs on the hermetic musl rootfs and the glibc userland alike.
