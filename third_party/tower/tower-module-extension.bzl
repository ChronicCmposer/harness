"""Module extension for the pinned tower Rust crate source archive.

third_party/tower/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       tower = use_extension(
           "//third_party/tower:tower-module-extension.bzl",
           "tower",
       )
       tower.archive(name = "tower")
       use_repo(tower, "tower")

Consumers then depend on //third_party/tower:tower or @tower//:tower.
"""

_PIN = Label("//third_party/tower:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/tower/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/tower/pin.json: field %r must be a string" % field)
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
        fail("third_party/tower/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/tower/pin.json: tower is a source-only pin")
    if "binary" in pin:
        fail("third_party/tower/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/tower/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/tower/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/tower/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/tower/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/tower/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/tower/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/tower/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/tower/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "tower",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_features = ["futures-core", "futures-util", "make", "pin-project-lite", "retry", "sync_wrapper", "timeout", "tokio", "util"],
    crate_name = "tower",
    edition = "2018",
    rustc_flags = [
        "--cap-lints=allow",
        '--check-cfg=cfg(feature, values("balance","buffer","discover","filter","full","futures-core","futures-util","hedge","limit","load","load-shed","log","make","pin-project-lite","ready-cache","reconnect","retry","spawn-ready","steer","sync_wrapper","timeout","tokio","tokio-stream","util"))',
        "--check-cfg=cfg(test)",
    ],
    deps = [
        "@futures_core//:futures_core",
        "@futures_util//:futures_util",
        "@pin_project_lite//:pin_project_lite",
        "@sync_wrapper//:sync_wrapper",
        "@tokio//:tokio",
        "@tower_layer//:tower_layer",
        "@tower_service//:tower_service",
    ],
    version = "%s",
)
""" % (version,)

def _tower_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(version))
_tower_archive = repository_rule(
    implementation = _tower_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the tower crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _tower_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _tower_archive(
                name = tag.name,
                pin = tag.pin,
            )

tower = module_extension(
    implementation = _tower_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
