# yq

Pinned [mikefarah/yq](https://github.com/mikefarah/yq) (MIT), shipped as the
official `yq_linux_arm64` static release asset recorded in `pin.json`.

## Why a prebuilt binary (Pattern B)

The preferred approach is a source-vendored `go_binary` built with the pinned
Go SDK. mikefarah/yq pulls in a large transitive Go module graph (cobra,
gopkg.in/yaml, etc.). Reproducing that graph with `go_repository` stanzas would
add many modules and their checksums to `MODULE.bazel`/`MODULE.bazel.lock` for
a single small CLI, and any partial reimplementation would not be the real yq.
This is the same trade-off `third_party/nativelink` already makes: pin a
release asset, verify its sha256, and expose a `native_binary`.

The pinned asset is Go's static build (CGO disabled), so it has no dynamic
section and runs on the hermetic musl rootfs.
