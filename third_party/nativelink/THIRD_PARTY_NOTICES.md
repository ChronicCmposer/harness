# Third-party notices: NativeLink

NativeLink is **not** uniformly licensed. The pinned version, release URL, and
hashes are recorded in `pin.json`.

## Functional Source License

Most of NativeLink is licensed under the Functional Source License 1.1 with an
Apache 2.0 future grant (`FSL-1.1-Apache-2.0`). It is source-available, not
OSI open source today, and each release converts to Apache-2.0 two years after
that release.

- License: https://github.com/TraceMachina/nativelink/blob/main/LICENSE
- Licensing overview: https://docs.nativelink.com/reference/oss-and-enterprise

## Business Source License modules

Two modules are licensed under the Business Source License 1.1 and are
compiled into the prebuilt binary:

- `nativelink-util/src/metrics.rs`
- `nativelink-worker/src/persistent_worker/{mod,pool,live_worker,protocol}.rs`

The metrics module is active by default and cannot be switched off. The
persistent-worker modules activate from Bazel action properties.

Because of these BSL modules, the NativeLink binary is not OSI open source
today.

## Transitive dependencies

The prebuilt binary embeds third-party Rust crates. Upstream is the authority
for the complete dependency set and the corresponding license texts; this
notice deliberately does not invent a transitive dependency list.

- Source and release: https://github.com/TraceMachina/nativelink
