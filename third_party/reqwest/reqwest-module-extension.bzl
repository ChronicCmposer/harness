"""Module extension for the pinned reqwest Rust crate source archive.

third_party/reqwest/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       reqwest = use_extension(
           "//third_party/reqwest:reqwest-module-extension.bzl",
           "reqwest",
       )
       reqwest.archive(name = "reqwest")
       use_repo(reqwest, "reqwest")

Consumers then depend on //third_party/reqwest:reqwest or @reqwest//:reqwest.
"""

_PIN = Label("//third_party/reqwest:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/reqwest/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/reqwest/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset"]:
        _require(pin, field)

    source_only = pin.get("source_only", False)
    if type(source_only) != "bool":
        fail("third_party/reqwest/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/reqwest/pin.json: reqwest is a source-only pin")
    if "binary" in pin:
        fail("third_party/reqwest/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/reqwest/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/reqwest/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/reqwest/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/reqwest/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/reqwest/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/reqwest/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/reqwest/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/reqwest/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "reqwest",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_features = ["__tls", "default-tls", "json", "native-tls"],
    crate_name = "reqwest",
    edition = "2021",
    rustc_flags = [
        "--cap-lints=allow",
        '--check-cfg=cfg(feature, values("__rustls","__rustls-ring","__tls","blocking","brotli","charset","cookies","default","default-tls","deflate","gzip","hickory-dns","http2","http3","json","macos-system-configuration","multipart","native-tls","native-tls-alpn","native-tls-vendored","rustls-tls","rustls-tls-manual-roots","rustls-tls-manual-roots-no-provider","rustls-tls-native-roots","rustls-tls-native-roots-no-provider","rustls-tls-no-provider","rustls-tls-webpki-roots","rustls-tls-webpki-roots-no-provider","socks","stream","system-proxy","trust-dns","zstd"))',
        "--check-cfg=cfg(test)",
    ],
    deps = [
        "@base64//:base64",
        "@bytes//:bytes",
        "@futures_core//:futures_core",
        "@http//:http",
        "@http_body//:http_body",
        "@http_body_util//:http_body_util",
        "@hyper//:hyper",
        "@hyper_tls//:hyper_tls",
        "@hyper_util//:hyper_util",
        "@log//:log",
        "@native_tls//:native_tls",
        "@percent_encoding//:percent_encoding",
        "@pin_project_lite//:pin_project_lite",
        "@rustls_pki_types//:rustls_pki_types",
        "@serde//:serde",
        "@serde_json//:serde_json",
        "@serde_urlencoded//:serde_urlencoded",
        "@sync_wrapper//:sync_wrapper",
        "@tokio//:tokio",
        "@tokio_native_tls//:tokio_native_tls",
        "@tower//:tower",
        "@tower_http//:tower_http",
        "@tower_service//:tower_service",
        "@url//:url",
    ],
    aliases = {
        "@native_tls//:native_tls": "native_tls_crate",
    },
    version = "0.12.28",
)
"""

def _reqwest_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(version))
_reqwest_archive = repository_rule(
    implementation = _reqwest_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the reqwest crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _reqwest_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _reqwest_archive(
                name = tag.name,
                pin = tag.pin,
            )

reqwest = module_extension(
    implementation = _reqwest_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
