# Preserved source-build namespace

This directory preserves the completed OpenCode v2.6.6 source-build work after
the active `third_party/opencode` package returned to the official prebuilt
v2.6.6 binary. All targets and tests under this namespace are tagged `manual`
so they are absent from the default active OpenCode graph and `bazel build //...`.
`OPENCODE_AUTH` and `serve --no-auth` are preserved here as source-build-only
behavior and are not active Harness OpenCode features.

To re-enable this source build later, wire the preserved module extension and
target definitions back into the active package deliberately and restore the
Bun toolchain wiring; do not rely on these manual targets from default builds.

# opencode

This package builds `opencode v2.6.6` for linux-arm64 from the pinned upstream
source archive, the committed offline npm manifest and build/auth overlay, and
the pinned Bun 1.4.4 execution toolchain. It does not download or vendor a
prebuilt OpenCode release archive. Bazel fetches the pinned GitHub tag archive
and pinned npm tarballs at repository-fetch time and verifies every download
against `pin.json` and `npm.lock.json`.

## Supported entrypoint

The only supported consumer entrypoint is `//third_party/opencode/source_build:opencode`.
That alias selects the source-built binary on supported platforms and fails at
analysis time everywhere else. `@opencode//` is the generated external source
repository and must not be depended on directly.

`:opencode` is tagged `manual`, so wildcard builds such as `bazel build //...`
skip it (and therefore do not fail on unsupported hosts). Build it explicitly
(`bazel build //third_party/opencode/source_build:opencode`) or via `bazel run //tools:verify`. The
platform caveat above still applies: on unsupported hosts the alias fails at
analysis time when built explicitly.

The internal `:opencode_bin` target runs the hermetic source build and feeds the
public alias; `:opencode_smoke` runs the sandboxed version/Bun-wrapper/ELF check
against that same binary without a duplicate build.

## Source pin and generated repository

`pin.json` is a source-only pin for the upstream `anomalyco/opencode` tag
archive:

- version `2.6.6`, asset `v2.6.6.tar.gz`, owner/repo `anomalyco/opencode`;
- upstream `https://github.com/anomalyco/opencode/archive/refs/tags/v2.6.6.tar.gz`;
- archive sha256 `fa288235fea6b2f9c3d0dd0247ce2fec169098383017a6c1ef7fb341f4060372`;
- `source_only: true` and strip prefix `opencode-2.6.6`.

`opencode-module-extension.bzl` exposes the `opencode` module extension used in
`MODULE.bazel`. It creates the external repository `@opencode`:

- extracts the verified source archive under `source/` and checks the extracted
  `package.json` name/version against `pin.json`;
- reads `npm.lock.json` and validates its package, workspace, patch, and
  install-script metadata at repository evaluation time;
- installs every committed `//third_party/opencode/source_build:overlay` file at its
  overlay-relative path under `source/` with `ctx.file`/`ctx.read`;
- downloads every manifest tarball to `npm-tarballs/NNNNNN.tgz` using Bazel
  `ctx.download(..., integrity = ...)` with the manifest's `sha512-...` SRI
  digest, without `bun install`, registry resolution, or host archive tools;
- writes `npm_tarballs.json` and exposes `@opencode//:source`,
  `@opencode//:source_package`, `@opencode//:npm_packages`,
  `@opencode//:npm_tarballs`, and `@opencode//:npm_manifest`.

Only linux/aarch64 is currently pinned; add a platform-specific pin before
consuming opencode on another host.

## Bumping the pin

Edit `pin.json` with the new source tag archive URL, sha256, asset, and
strip prefix. Regenerate `npm.lock.json` from the matching upstream tag with
`//third_party/opencode/source_build/tools/opencode_deps:opencode_deps`, refresh any overlay base hashes, and
update the versions in `BUILD.bazel`, `opencode_auth_test/auth_test.go`, and
the version/provenance references. There is no prebuilt binary pin, download,
or `native_binary` generation path.

To refresh or rebase the committed overlay onto a new upstream tag:

1. Extract the pinned source archive (or check out the upstream tag) and copy
   only the overlaid upstream paths listed below into `overlay/`, keeping the
   minimal diff and no generated files or secrets.
2. Record each overlaid file's upstream base sha256 in this README and update
   the payload hashes with `(cd third_party/opencode/source_build/overlay && sha256sum
   packages/... > overlay.sha256)`.
3. Verify with `(cd third_party/opencode/source_build/overlay && sha256sum -c
   overlay.sha256)`, `bazel build //third_party/opencode/source_build:opencode`, and the
   auth/smoke/verifier tests listed under "Hermetic build pipeline".

## Offline npm manifest

`npm.lock.json` is generated from upstream `anomalyco/opencode` tag `v2.6.6`
(commit `bd15a6c20e7fc1af357e209f5627f184e644c40c`) using its `package.json`,
`bun.lock`, workspace `package.json` files, and `patches/*.patch`
(`bun.lock` sha256 `3473916f25aafb958884cbe150300f25817a2aaa7817b423cf9da40362fb7fca`,
`package.json` sha256 `1b697536b37fda599c0e516278bc428f025942b66db0497a066376e64474fac1`).
It records:

- 1,039 target-compatible (`linux`/`arm64`/`glibc`) registry packages with fixed
  `https://registry.npmjs.org/...` tarball URLs, lockfile SRI integrity values
  (`sha512-...`), normalized `dest` paths, full extraction mode, platform
  filters, and patch references; workspace entries and platform-incompatible
  packages (including incompatible nested ancestors and `-musl` variants) are
  excluded.
- 36 workspace symlink mappings (`node_modules/<name>` to workspace path).
- 11 locked dependency patches from v2.6.6 `bun.lock` (`patches/*.patch`) with
  SHA-256 hashes; each patch is attached to every target-compatible package it
  targets. Upstream `package.json` declares 14 `patchedDependencies`; the three
  targets absent from v2.6.6 `bun.lock` (`@ai-sdk/mistral@3.0.51`,
  `@ai-sdk/google@3.0.73`, `@standard-community/standard-openapi@0.2.9`)
  are not installed by the locked graph and are not applied.
- Install-script policy `never_run`: all 5 locked packages with
  `hasInstallScript` (`workerd` variants and `esbuild@0.28.2`) are marked
  `not_run`; lock `trustedDependencies` (`esbuild`) and upstream `package.json`
  `trustedDependencies` (`esbuild`, `node-pty`, `protobufjs`) are recorded, but
  no install script runs in the sandbox.

Regenerate after changing the pinned source tag (authoring only; no build or
fetch action invokes this generator or the network):

```sh
bazel run //third_party/opencode/source_build/tools/opencode_deps:opencode_deps -- \
  --source /path/to/opencode-v2.6.6 \
  --out "$PWD/third_party/opencode/source_build/npm.lock.json"
bazel run //third_party/opencode/source_build/tools/opencode_deps:opencode_deps -- \
  --validate "$PWD/third_party/opencode/source_build/npm.lock.json"
bazel test //third_party/opencode/source_build/tools/opencode_deps:opencode_deps_test
```

`--validate` checks manifest shape, URLs, integrity, sorted ordering, unique
safe destinations, workspace links, patch references, and install-script
disposition without network access. The generator accepts the source directory
or a tag `tar.gz` archive.

## Build overlay and auth toggle

`overlay/` is the minimal upstream-path overlay for the offline headless
v2.6.6 build and the optional server-auth toggle:

- `packages/cli/script/build.ts` (base sha256
  `44404d705d57c2b51db853640b5e980eb4393bf9eb9ae4792c61ee88afee1f69`) forces
  `OPENCODE_TARGET=linux-arm64` (rejecting other targets), removes the
  `bun install` step (`--skip-install` behavior, so no optional native package
  download), forces `--skip-web-ui` (empty app archive; no Rune Web/desktop
  bundle), applies upstream `--skip-ripgrep` behavior (`bundled` is
  `undefined`, removing the GitHub ripgrep download), and rejects
  `BUN_COMPILE_RELEASE` so Bun comes from the pinned 1.4.4 toolchain rather
  than a GitHub release download. Passing the upstream `--skip-install`,
  `--skip-web-ui`, or `--skip-ripgrep` flags remains harmless.
- `packages/cli/src/env.ts` (base sha256
  `5775e3e3e77687d596f15db4fdc98638564d075c3098eb8af3d7a919c5e295d8`)
  adds the `OPENCODE_AUTH` boolean config defaulting to `true`, leaving
  `OPENCODE_PASSWORD`, the legacy `OPENCODE_SERVER_PASSWORD` fallback, and
  `Env.session()` credential stripping unchanged.
- `packages/cli/src/commands/commands.ts` (base sha256
  `37d72c043c909449cff054e56f43ad7250ecaf61c7ec38e75dfe6705f149f8b4`) and
  `packages/cli/src/commands/handlers/serve.ts` (base sha256
  `b136a083952d0b281f068183e2886652e3fe6271473a1b50b0ddf3fdbd86dc55`)
  add the `serve --no-auth` boolean flag and pass it to `ServerProcess.run`.
- `packages/cli/src/server-process.ts` (base sha256
  `397f567fe018819e650cbea17ce6e245f08b88845d08cd748e5c85f4e740de8c`)
  parses `OPENCODE_AUTH`, applies `--no-auth` precedence, leaves the password
  undefined when auth is disabled, skips random/persisted password creation,
  printing, and registration, and preserves upstream password resolution when
  auth is enabled.
- `packages/cli/src/services/service-registration.ts` (base sha256
  `56b2d47d26b86ee52b6f3f684b57752ef6bdce756ca877c630d8fb03ff25bba5`)
  makes the registered service password optional and omits the `password`
  field when disabled; the v2.6.6 client `Service.Info` schema already accepts
  an optional password.
- `packages/server/src/process.ts` (base sha256
  `dd0130e0ccabdc6e621aeea25bbb8a0d666cd6a5c244c534ea8e8c9e3fa2b595`)
  removes the unconditional `Missing server password` failure, passes the
  optional password into `ServerAuth.Config`, and guards the pre-router
  `/api/info` readiness and general dispatch auth checks with
  `ServerAuth.required`.
- `packages/server/src/handlers/server.ts` (base sha256
  `0f274abff032152444360904416066a903e1b549841f4ac6dce537366283bd4e`)
  lets pairing-code redemption return an empty session token when auth is
  disabled while preserving enabled session-token issuance.
- Upstream v2.6.6 `packages/server/src/routes.ts`, `auth.ts`, and
  `middleware/authorization.ts` already represent an absent password and gate
  the authorization layer on `ServerAuth.required`; the pty, persistent-pty,
  mcp, and machine handlers already guard ticket/authorization checks with
  `ServerAuth.required`. They are not overlaid.

The auth-off design follows the prior-art `serve-no-auth` work from the
unmerged upstream branch in the local OpenCode checkout (`/root/dev/opencode`),
but v2.6.6 ships no such toggle; the overlay supplies both `OPENCODE_AUTH`
(default `true`) and `serve --no-auth` so upstream behavior remains unchanged
outside Harness.

Auth semantics:

- Auth is enabled by default: `OPENCODE_AUTH` unset or a true value
  (`true`/`yes`/`on`/`1`/`y`) requires a password using the upstream
  `OPENCODE_PASSWORD`, legacy `OPENCODE_SERVER_PASSWORD` fallback, and random
  foreground/managed-service password behavior, with Basic username
  `opencode`. Environment-provided passwords are never printed or logged.
- `OPENCODE_AUTH=false` (or another false literal: `false`/`no`/`off`/`0`/`n`)
  or `serve --no-auth` disables authentication. No password is required,
  generated, printed, or registered; any `OPENCODE_PASSWORD`,
  `OPENCODE_SERVER_PASSWORD`, or stale `service.json` password is ignored; the
  service registration omits `password`; and Basic, session/pairing, ticket,
  SSE, WebSocket, route, and pre-router checks are bypassed via
  `ServerAuth.required` being false.
- `serve --no-auth` overrides a valid `OPENCODE_AUTH=true`. `OPENCODE_AUTH` is
  always parsed, so invalid values fail at config parse time even when
  `--no-auth` is supplied.
- When auth is enabled, missing or empty password input keeps upstream random
  password behavior (printed in the foreground, or persisted and registered
  for the managed service), and authenticated requests without valid Basic
  credentials receive `401`.

- `overlay/overlay.sha256` pins every overlay payload file (including
  `packages/cli/script/build.ts` sha256
  `a6cafddb01ab340886e4ab2ea4db1531f2859787f59e29f23f1f9e80ad53924b`).

Upstream `opencode-pty.ts`, `ripgrep.ts`, and `app-assets.ts` are not overlaid:
PTY resolves the pre-staged `@opencode/pty` and `@opencode/pty-linux-arm64-gnu`
packages from `npm.lock.json`, and web/ripgrep are disabled through `build.ts`.

Verify the overlay with
`(cd third_party/opencode/source_build/overlay && sha256sum -c overlay.sha256)` or
`bazel build //third_party/opencode/source_build:overlay`. The
`//third_party/opencode/source_build:overlay` filegroup feeds the staged source build;
`//third_party/opencode/source_build:opencode` is the source-built public target.

Source-built auth behavior is exercised by
`bazel test --workspace_status_command=/bin/true --nocache_test_results //third_party/opencode/source_build/opencode_auth_test:opencode_auth_test`,
which runs the source-built binary from `//third_party/opencode/source_build:opencode` on
loopback test ports for disabled env/flag startup, ignored dummy passwords,
invalid `OPENCODE_AUTH` failures, enabled default/environment/legacy credentials,
service registration with and without passwords, and SSE/route/pairing-session
auth paths.

## Hermetic build pipeline

`opencode_build.bzl` provides the `opencode_build` executable rule and the
`opencode_smoke` verification rule. `//third_party/opencode/source_build:opencode_bin`
consumes `@opencode//:source`, `@opencode//:source_package`,
`@opencode//:npm_packages`, `:overlay`, and `:npm.lock.json`:

- writes deterministic source and overlay manifests and verifies installed
  overlay hashes;
- runs `//third_party/opencode/source_build/opencode_node_modules:opencode_node_modules`,
  the hermetic Go assembler. It copies the staged source tree, verifies each
  tarball's SRI integrity, extracts only declared package members after
  stripping each archive's single top-level directory (normally `package/`,
  e.g. `ws/` for `@types/ws`) in deterministic manifest order, filters packages
  incompatible with the manifest target (`linux`/`arm64`/`glibc`, including
  nested ancestors and `-musl` names), creates relative workspace symlinks,
  and applies the manifest's locked dependency patches with exact-once anchor
  checks after verifying each patch file's sha256. It uses Go's standard
  `archive/tar`, `compress/gzip`, and unified-diff handling, rejects path
  traversal, conflicting or exact duplicate members, duplicate destinations,
  unsafe symlinks, missing packages/anchors, and unsupported install-script
  dispositions (identical normalized duplicates such as
  `package/./dist/index.js` are compared byte-for-byte and accepted), and never
  runs a package manager or install script;
- validates required glibc linux/arm64 packages (`@opencode/pty-linux-arm64-gnu`,
  `@parcel/watcher-linux-arm64-glibc`, `@number0/iroh-linux-arm64-gnu`) and
  workspace links;
- runs the toolchain-resolved Bun 1.4.4 from `//third_party/bun:bun_bin` with
  `OPENCODE_TARGET=linux-arm64`, `OPENCODE_VERSION=2.6.6`,
  `OPENCODE_CHANNEL=latest`, `--single --skip-install --skip-web-ui
  --skip-ripgrep`, isolated scratch `HOME`/`TMPDIR`/`BUN_INSTALL_CACHE_DIR`,
  sanitized environment (`PATH=/nonexistent`, no telemetry), proxy fail-fast
  variables, and no `BUN_COMPILE_RELEASE`/network instruction;
- checks the output ELF and package metadata and publishes only the executable
  binary.

`aquery` shows one `OpenCodeSourceBuild` action whose env is
`[BUN_DISABLE_TELEMETRY=1, DO_NOT_TRACK=1, HOME=/nonexistent, NO_COLOR=1,
PATH=/nonexistent]` and whose inputs/tools are only the pinned Go tools, Bun
1.4.4, source/overlay/npm manifests, and 1,039 pinned tarballs. No shell,
host `tar`/`unzip`/`patch`, `bun install`, or `BUN_COMPILE_RELEASE` step runs.

`//third_party/opencode/source_build:opencode_smoke` runs the source-built binary in the
sandbox and asserts `opencode v2.6.6`, the aarch64 ELF format, and
`BUN_BE_BUN=1` reporting Bun `1.4.4`.

```sh
bazel build //third_party/opencode/source_build:opencode
bazel build //third_party/opencode/source_build:opencode_smoke
bazel test //third_party/opencode/source_build/opencode_auth_test:opencode_auth_test
bazel test //third_party/opencode/source_build/opencode_node_modules:opencode_node_modules_test
bazel test //third_party/opencode/source_build/opencode_build_tool:opencode_build_tool_test
bazel test //third_party:verifier_test
```

Capability trade-offs: the headless binary embeds no Rune Web assets, and
ripgrep is not embedded, so runtime grep/search relies on system `rg`,
`OPENCODE_RIPGREP_PATH`, or upstream's runtime fallback; there is no build-time
fetch. Bun compile embeds resolved module path constants containing the scratch
root, so outputs are not bit-identical across scratch roots (the upstream
prebuilt binary likewise embeds its CI path); functional and hermetic behavior
are unaffected.

## License and provenance

opencode v2.6.6 is MIT-licensed (see `LICENSE` and `NOTICE`). The source build
uses the pinned Bun 1.4.4 execution toolchain from `//third_party/bun` and the
pinned npm packages recorded in `npm.lock.json`. See the upstream repository
(https://github.com/anomalyco/opencode) and the binary's embedded notices for
the full set of third-party licenses.
