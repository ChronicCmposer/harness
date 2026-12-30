# brave-search-mcp

Pinned source dependency for `@brave/brave-search-mcp-server` (MIT) and its
complete runtime dependency closure.

## Pinning and staging

`pin.json` records the upstream npm source tarball and every runtime
dependency tarball by URL and lowercase SHA-256, with the exact `node_modules`
destination used by the resolved npm dependency tree (96 dependency tarballs;
duplicate nested packages keep their nested locations). The module extension
downloads and verifies every tarball at fetch time, extracts them without
running npm or bun install, and generates the external repository's
`BUILD.bazel` from code. No package bytes are committed to this repository.

`//third_party/brave-search-mcp:pin.json` and
`//third_party/brave-search-mcp:brave-search-mcp-module-extension.bzl` form the
third-party verification contract.

## Bundle target

`//third_party/brave-search-mcp:bundle` runs the pinned OpenCode binary in Bun
mode (`BUN_BE_BUN=1`, with an empty PATH / no Node) over the pinned entry point
`node_modules/@brave/brave-search-mcp-server/dist/index.js` and produces a
single-file ESM bundle `index.js` in Bazel outputs only. The artifact is not
checked into git. It is packaged at `config/opencode/mcp/brave-search/index.js`
in the OpenCode deployment archive; at runtime it runs under `/bin/bun`
or `BUN_BE_BUN=1 /bin/opencode` with no Node, npm, npx, or network needed for
MCP initialization. `BRAVE_API_KEY` comes from the runtime environment.

## Test

`//third_party/brave-search-mcp:runtime_test` stages the bundle and pinned
OpenCode binary in a bubblewrap root with `PATH=/nonexistent`, no Node binary,
and `--unshare-net`, sends a JSON-RPC `initialize` request, and asserts the
response reports the pinned `brave-search-mcp-server` version.

## License and provenance

The server is MIT (`LICENSE`, copied verbatim from the pinned upstream
tarball). `NOTICE` records upstream provenance and the bundle contract;
`THIRD_PARTY_NOTICES` lists every pinned package with its declared license;
versions, URLs, and SHA-256 digests are recorded in `pin.json`.
