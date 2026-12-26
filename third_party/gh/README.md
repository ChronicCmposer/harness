# gh

This package pins the official linux-arm64 GitHub CLI (`gh`) v2.108.0
release archive. Bazel fetches the pinned tarball at build time, verifies the
archive and extracted binary against `pin.json`, strips the binary with
`llvm-strip`, verifies the stripped digest, and generates a `native_binary`
target.

## Supported entrypoint

The only supported consumer label is `//third_party/gh:gh`. It selects
`@gh//:gh_bin` on linux/aarch64 and fails at analysis time everywhere else.
`:gh` is tagged `manual`, so wildcard builds such as `bazel build //...` skip
it on unsupported hosts.

## Prebuilt pin

`pin.json` is the single source of truth for the release archive:

- version `2.108.0`, owner/repo `cli/cli`;
- upstream
  `https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_linux_arm64.tar.gz`;
- archive sha256
  `46bb1b078dc84ce817b6a14dc1eeb3e1d7c7e6c16f61a84b73ed8a2f4466df02`;
- extracted binary `gh` with binary sha256
  `d7f9fa5505fb353d7d9f885a63d5a5e18aa537a85311139a3d4f4e60c1437c36`;
- stripped binary sha256
  `32136e40913ce7a41b13b69431a54f548de0f2865082ff093b8290567fd6e581`;
- `strip_prefix` `gh_2.108.0_linux_arm64/bin`.

`gh-module-extension.bzl` exposes the `gh` module extension used in
`MODULE.bazel`. It downloads and extracts the verified tarball, verifies the
extracted binary, strips it with `//third_party/llvm-strip:strip`, verifies the
stripped digest, and generates the external `@gh` repository's `BUILD.bazel`.

Only linux/aarch64 is currently pinned. The upstream binary is a statically
linked Go executable.

## Runtime integration

The OpenCode image installs the binary at `/bin/gh`. The default `gh` config
directory `/config/gh` is provided by the existing `/config` mount, so no
dedicated mount or deploy environment change is needed. The deploy credential
allowlist is unchanged; operators provide `gh` credentials through the mounted
`/config/gh` directory.

## Bumping the pin

Edit `pin.json` and update `version`, `upstream`, `sha256`, `asset`,
`binary_sha256`, `stripped_binary_sha256`, and `strip_prefix` together. Update
this README and `NOTICE` alongside the pin.

## License and provenance

gh v2.108.0 is MIT-licensed (see `LICENSE` and `NOTICE`). See the upstream
repository (https://github.com/cli/cli) for the full source and release
provenance.
