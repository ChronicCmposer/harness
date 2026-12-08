# Contract — 20261207T052807Z-this-design-a7f3

Frozen interface contract for this multi-lane run. Append-only after wave 1 spawns.

## Shared interfaces

- `third_party/<dep>/pin.json` follows `verifier.go`: name, version, upstream, sha256, owner_repo, asset; source tarballs set `source_only: true` + non-empty `strip_prefix`; raw-file pins set `binary_sha256 == sha256`; bash adds `patches: [{asset,url,sha256}]` in order.
- Each `third_party/<dep>/<dep>-module-extension.bzl` defines a `module_extension` + `repository_rule`, reads `pin.json` via `ctx.read` + `json.decode`, fetches only with `sha256` from the pin, and installs exactly one `ctx.file("BUILD.bazel", _render_build_file(...))` whose renderer is a static string. No `ctx.attr.build_file`.
- In-repo `third_party/<dep>/BUILD.bazel` exports `pin.json` and the extension; Wave 3 adds `alias(name="<dep>", actual="@<dep>//:<dep>")`.
- `verifier.go` requires `ctx.download(executable=True)` only when the pin declares `binary`; raw file/patch downloads need no executable bit.

## Schemas and types

- Entrypoints are C `int main(int argc, char **argv, char **envp)` calling `execve(EXEC_PATH, argv, envp)`; on failure they write one line to stderr and `_exit(127)`.
- Image rootfs: all executables at `/bin`; `bash` at `/bin/bash`; `/bin/sh -> /bin/bash`; applet symlinks `/bin/<applet> -> /bin/busybox` excluding `sh`; CA at `/etc/ssl/certs/ca-certificates.crt`; `/etc/passwd`, `/etc/group`, and `/tmp` (mode 1777).
- OCI config: `os=linux`, `architecture=arm64`, entrypoint `/bin/entrypoint`; no `cmd`.

## Error semantics

- A missing or failed `execve` target exits 127, never 0.
- A pin or extension that fails `verifier.go` blocks the gate; no lane may weaken the verifier to pass.
- A failed per-wave verify writes `<n>.blocked-<k>.md`; it is never reported as passed.

## Acceptance criteria per lane

- w1-verifier: verifier accepts non-executable downloads when the pin has no `binary`; the bazelisk pin still requires `executable=True`; tests cover both.
- w1-toolchain: `bazel build //toolchains:smoke` succeeds through `@llvm//platforms:linux_aarch64_musl`; aliases resolve; `.bazelrc` sets the platform.
- w2-git: pin 2.56.1; extension fetches and overlays a `cc_binary` producing a static git; verifier test passes.
- w2-bash: base 5.3 plus 20 patches applied in order with `-p0`; static bash; verifier passes.
- w2-busybox: pinned source builds a static busybox via a rules_cc overlay; applet config excludes `sh`; verifier passes.
- w2-zlib, w2-openssl, w2-curl, w2-expat: source pins build static libraries; verifier passes.
- w2-ca: pin certdata.txt at the frozen commit; Go converter emits a trust-filtered PEM; verifier passes.
- w3-module: `bazel build //...` builds every alias and external dep; `bazel test //third_party/...` passes.
- w4-core: both `oci_image` targets build; entrypoints exec the right `/bin` path; the applet tar contains no `sh` symlink.
## Environment Fidelity

EF9: not applicable — build-only run; no readiness or metrics surface
EF10: not applicable — no egress or publish pacing
