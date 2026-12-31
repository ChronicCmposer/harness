# third_party

Vendored source code and third-party integration points live here.

Prefer normal Bazel module dependencies in `MODULE.bazel`. When source must be
vendored, add a `BUILD.bazel` beside it and define explicitly loaded targets.

The `opencode` package pins the official prebuilt linux-arm64 release archive
and binary. The `gh` package pins the GitHub CLI linux-arm64 release archive
and stripped binary. The `browse` package pins the `@opencode/browse-linux-arm64`
npm tarball and native linux-arm64 relay/MCP binary. The `bubblewrap` package
pins the test-only Debian bookworm arm64 bubblewrap packages and shared-library
closure used by `//tools/bwrap`. The earlier source build is preserved under
`third_party/opencode/source_build/` with `manual` targets; `bun` pins the Bun
execution toolchain used by that preserved source build. The
`magic-context-dashboard` package pins the Magic Context repository commit
recorded in its `pin.json` as a source-only archive for the serve-only dashboard
build. See each package's `README.md`, `NOTICE`, and `pin.json` for
provenance, verification, and update steps; pinned versions, URLs, and hashes
live in each `pin.json`.

## Verification

`//third_party:third_party_verification` runs the verifier against each
third-party subpackage's `pin.json`, `BUILD.bazel`, and
`*-module-extension.bzl` contract.

The Rust crates (`adler2`, `aho_corasick`, `async_trait`, `atomic_waker`, `axum`, `axum_core`, `base64`, `bitflags`, `block_buffer`, `bytes`, `cfg_if`, `chacha20`, `chrono`, `cpufeatures`, `crc32fast`, `crypto_common`, `darling`, `darling_core`, `darling_macro`, `digest`, `dirs`, `dirs_sys`, `displaydoc`, `dyn_clone`, `equivalent`, `errno`, `fallible_iterator`, `fallible_streaming_iterator`, `fastrand`, `filetime`, `flate2`, `flume`, `foldhash`, `foreign_types`, `foreign_types_shared`, `form_urlencoded`, `futures`, `futures_channel`, `futures_core`, `futures_executor`, `futures_io`, `futures_macro`, `futures_sink`, `futures_task`, `futures_util`, `generic_array`, `getrandom`, `getrandom_v0`, `hashbrown`, `hashlink`, `http`, `http_body`, `http_body_util`, `httparse`, `httpdate`, `hybrid_array`, `hyper`, `hyper_tls`, `hyper_util`, `iana_time_zone`, `icu_collections`, `icu_locale_core`, `icu_normalizer`, `icu_normalizer_data`, `icu_properties`, `icu_properties_data`, `icu_provider`, `ident_case`, `idna`, `idna_adapter`, `if_addrs`, `indexmap`, `ipnet`, `itoa`, `jiff`, `jiff_core`, `lazy_static`, `libc`, `libsqlite3_sys`, `linux_raw_sys`, `litemap`, `log`, `matchit`, `md5`, `mdns_sd`, `memchr`, `mime`, `miniz_oxide`, `mio`, `native_tls`, `num_traits`, `once_cell`, `openssl_macros`, `openssl_probe`, `openssl_rs`, `openssl_sys`, `option_ext`, `pastey`, `percent_encoding`, `pin_project_lite`, `potential_utf`, `proc_macro2`, `quote`, `rand`, `rand_core`, `ref_cast`, `ref_cast_impl`, `regex`, `regex_automata`, `regex_syntax`, `reqwest`, `rmcp`, `rmcp_macros`, `rusqlite`, `rustix`, `rustls_pki_types`, `rustversion`, `ryu`, `schemars`, `schemars_derive`, `serde`, `serde_core`, `serde_derive`, `serde_derive_internals`, `serde_json`, `serde_path_to_error`, `serde_urlencoded`, `sha2`, `signal_hook_registry`, `slab`, `smallvec`, `socket2`, `socket_pktinfo`, `spin`, `sse_stream`, `stable_deref_trait`, `strsim`, `syn`, `syn_v3`, `sync_wrapper`, `synstructure`, `tar`, `tempfile`, `thiserror`, `thiserror_impl`, `tinystr`, `tinyvec`, `tokio`, `tokio_macros`, `tokio_native_tls`, `tokio_stream`, `tokio_util`, `tower`, `tower_http`, `tower_layer`, `tower_service`, `tracing`, `tracing_attributes`, `tracing_core`, `try_lock`, `typenum`, `unicode_general_category`, `unicode_ident`, `unicode_normalization`, `url`, `utf8_iter`, `utf_types`, `uuid`, `want`, `writeable`, `yoke`, `yoke_derive`, `zerofrom`, `zerofrom_derive`, `zeroize`, `zerotrie`, `zerovec`, `zerovec_derive`, `zmij`)
follow the same per-package contract: `third_party/<crate>/pin.json`
pins the crates.io `.crate` archive as a `source_only` download, the matching
`<crate>-module-extension.bzl` fetches it and generates the crate's BUILD from
that pin, and `BUILD.bazel` exports both plus a public `@<crate>//:<crate>`
alias. Shared crates keep one pin across Harness and the dashboard (newer
semver-compatible version wins). The serde, rustversion, libsqlite3_sys,
ref_cast, thiserror, and unicode_general_category pins also keep their source
`patches/` and `overlays/` beside the pin and apply them when the extension
renders the BUILD. The ref_cast and thiserror extensions render their overlays
through the shared `pin_overlay.bzl` helper, which `pin_overlay_test` covers.

The `rmcp` pin enables the server-side runtime feature set; the shared
`futures_*`, `getrandom`, and `tracing` pins expose the features it requires
(async/await, channel, sink, io, system RNG, and instrumentation attributes).
The `mdns_sd` pin reuses the shared `mio`, `socket2`, and `libc` pins and
adds its `flume`, `if_addrs`, `socket_pktinfo`, and `spin` companions.
