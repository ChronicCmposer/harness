# opencode

This package pins and downloads the official prebuilt `opencode v2.6.7`
linux-arm64 binary from the upstream GitHub release pinned in `pin.json`. It
does not build OpenCode from source or vendor the archive bytes; Bazel fetches
the release archive at build time from the pinned URL, verifies the archive and
the extracted binary against `pin.json`, strips the extracted binary with the
pinned `//third_party/llvm-strip:strip` tool, and verifies the stripped binary
against `pin.json`.

## Supported entrypoint

The only supported consumer entrypoint is `//third_party/opencode:opencode`.
That alias selects `@opencode//:opencode_bin` on linux/aarch64 and fails at
analysis time everywhere else. `@opencode//:opencode_bin` is the external
implementation detail and must not be depended on directly.

`:opencode` is tagged `manual`, so wildcard builds such as `bazel build //...`
skip it (and therefore do not fail on unsupported hosts). Build it explicitly
(`bazel build //third_party/opencode:opencode`) or via `bazel run //tools:verify`.
The platform caveat above still applies: on unsupported hosts the alias fails
at analysis time when built explicitly.

## Prebuilt pin

`pin.json` is the single source of truth for the release archive:

- version `2.6.7`, asset `opencode-linux-arm64.tar.gz`, owner/repo
  `anomalyco/opencode`;
- upstream
  `https://github.com/anomalyco/opencode/releases/download/v2.6.7/opencode-linux-arm64.tar.gz`;
- archive sha256
  `0dfa90d9c80b232d017b6d14432306e47ed491eb9e99efdf2a8c2b4e261ee184`;
- extracted binary `opencode` with binary sha256
  `1eeba81d810fff55f6cfbbacbeb566ee8b39c542b21650137000879294643634`;
- stripped binary sha256
  `eb9f89d44b82f596c30508d82bb3b58f0e441ceb8fd228c75e9052d7154ce1ee`
  (produced by the pinned `//third_party/llvm-strip:strip --strip-all`);
- empty `strip_prefix` (the archive stores `opencode` at its root).

`opencode-module-extension.bzl` exposes the `opencode` module extension used in
`MODULE.bazel`. It downloads and extracts the verified release archive,
verifies the extracted binary sha256 against `pin.json`, runs the pinned
`//third_party/llvm-strip:strip` tool with `--strip-all` on the extracted
binary, verifies the resulting stripped binary sha256 against `pin.json`, and
generates the external `@opencode` repository's `BUILD.bazel` with a
`native_binary` named `opencode_bin` whose `src` and `out` are the pin-derived
stripped `opencode` binary.

Only linux/aarch64 is currently pinned; add a platform-specific pin before
consuming opencode on another host.

## Preserved source-build work

The earlier hermetic OpenCode v2.6.6 source build is preserved under
`third_party/opencode/source_build/`. It contains the source-only pin, source
module extension, source build definitions, offline `npm.lock.json`, committed
`overlay/`, Go build/assembler tools, auth integration test, dependency
generator, and source-build documentation notes. Preserved targets and tests
there are tagged `manual` so they are absent from the default active OpenCode
graph and `bazel build //...`.

The source-build-only `OPENCODE_AUTH` / `serve --no-auth` toggle is preserved
there as historical source-build behavior. It is not part of the prebuilt
v2.6.7 binary and `OPENCODE_AUTH` is no longer an active Harness OpenCode
feature. The official prebuilt v2.6.7 binary always requires or generates a
server password.

## Harness server password credential

The active Harness OpenCode image uses this prebuilt v2.6.7 binary and
therefore always requires a server password. `deploy` provisions the separate
encrypted credential `/etc/opencode/credentials/opencode-password.cred`
(credential name `opencode-password`, option `--password-credential-file`):
missing credentials are generated from 32 OS-CSPRNG bytes encoded as 64
lowercase hex characters, existing credentials are preserved across ordinary
deploys, and `--rotate-password` atomically replaces one.
`systemd/harness-opencode.service` loads it with
`LoadCredentialEncrypted=opencode-password:...`, bind-mounts only the decrypted
`${CREDENTIALS_DIRECTORY}/opencode-password` file read-only at
`/run/opencode-password`, and passes
`OPENCODE_PASSWORD_FILE=/run/opencode-password`. `/bin/entrypoint` trims
exactly one trailing newline, sets `OPENCODE_PASSWORD`, and fails closed on
missing, unreadable, non-regular, empty, oversized, malformed, or conflicting
password-file configuration without launching `/bin/opencode`. Optional
`OPENCODE_CORS` in the same environment is validated as comma-separated bare
HTTP(S) origins and expanded to repeated `serve --cors <origin>` flags; unset
or non-`serve` invocations ignore it, and malformed values fail closed before
exec.

Rotation takes effect after restarting `harness-opencode.service` so systemd
decrypts the new credential. All server routes use HTTP Basic auth with
username `opencode`; browsers store the stable password in their password
manager and local CLI users export `OPENCODE_PASSWORD` themselves. Loopback
binding and `ctr run --net-host` are not a security boundary. See
`deploy/README.md` and `docs/opencode-config-migration.md` for the complete
operator contract.

The Magic Context dashboard container reuses the same encrypted
`opencode-password` credential: `systemd/harness-dashboard.service` mounts only
`${CREDENTIALS_DIRECTORY}/opencode-password` read-only at
`/run/opencode-password` and passes `OPENCODE_PASSWORD_FILE`. The dashboard
image installs the static `/bin/opencode-cli-shim` from
`third_party/opencode/opencode-cli-shim.rs` as `/bin/opencode-cli-shim` with a
`/bin/opencode` symlink; it reads the password file and uses
`OPENCODE_SERVER_URL` (default `http://127.0.0.1:4096`) for its limited
`--version`, `models`, and `api model.list` commands. The OpenCode image does
not install the shim.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`, `binary`,
`binary_sha256`, `stripped_binary_sha256`, and `strip_prefix` together.
`sha256` pins the release tarball; `binary_sha256` pins the extracted binary
named by `binary`; `stripped_binary_sha256` pins the binary after the repository
rule runs the pinned `//third_party/llvm-strip:strip --strip-all` on it. There
is no overlay file: the module extension constructs the external `BUILD.bazel` in
code from `pin.json`. Update this README, `NOTICE`, and the OpenCode pin fixture
in `third_party/verifier_test.go` alongside the pin.

## License and provenance

opencode v2.6.7 is MIT-licensed (see `LICENSE` and `NOTICE`). The prebuilt
binary bundles the Bun runtime and third-party npm packages; see the upstream
repository (https://github.com/anomalyco/opencode) and the binary's embedded
notices for the full set of third-party licenses.
