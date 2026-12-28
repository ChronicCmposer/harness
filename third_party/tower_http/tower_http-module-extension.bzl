"""Module extension for the pinned tower_http Rust crate source archive.

third_party/tower_http/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       tower_http = use_extension(
           "//third_party/tower_http:tower_http-module-extension.bzl",
           "tower_http",
       )
       tower_http.archive(name = "tower_http")
       use_repo(tower_http, "tower_http")

Consumers then depend on //third_party/tower_http:tower_http or @tower_http//:tower_http.
"""

_PIN = Label("//third_party/tower_http:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/tower_http/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/tower_http/pin.json: field %r must be a string" % field)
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
        fail("third_party/tower_http/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/tower_http/pin.json: tower_http is a source-only pin")
    if "binary" in pin:
        fail("third_party/tower_http/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/tower_http/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/tower_http/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/tower_http/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/tower_http/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/tower_http/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/tower_http/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/tower_http/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/tower_http/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "tower_http",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_features = ["follow-redirect", "futures-util"],
    crate_name = "tower_http",
    edition = "2018",
    rustc_flags = [
        "--cap-lints=allow",
        '--check-cfg=cfg(feature, values("add-extension","auth","catch-panic","compression-br","compression-deflate","compression-full","compression-gzip","compression-zstd","cors","csrf","decompression-br","decompression-deflate","decompression-full","decompression-gzip","decompression-zstd","default","follow-redirect","fs","full","futures-util","limit","map-request-body","map-response-body","metrics","normalize-path","on-early-drop","propagate-header","redirect","request-id","sensitive-headers","set-header","set-status","timeout","trace","util","validate-request"))',
        "--check-cfg=cfg(test)",
    ],
    deps = [
        "@bitflags//:bitflags",
        "@bytes//:bytes",
        "@futures_util//:futures_util",
        "@http//:http",
        "@http_body//:http_body",
        "@percent_encoding//:percent_encoding",
        "@pin_project_lite//:pin_project_lite",
        "@tower//:tower",
        "@tower_layer//:tower_layer",
        "@tower_service//:tower_service",
        "@url//:url",
    ],
    version = "%s",
)
""" % (version,)

def _tower_http_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(version))
_tower_http_archive = repository_rule(
    implementation = _tower_http_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the tower_http crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _tower_http_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _tower_http_archive(
                name = tag.name,
                pin = tag.pin,
            )

tower_http = module_extension(
    implementation = _tower_http_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
