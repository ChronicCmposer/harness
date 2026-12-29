"""Module extension for the pinned tower_service Rust crate source archive.

third_party/tower_service/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       tower_service = use_extension(
           "//third_party/tower_service:tower_service-module-extension.bzl",
           "tower_service",
       )
       tower_service.archive(name = "tower_service")
       use_repo(tower_service, "tower_service")

Consumers then depend on //third_party/tower_service:tower_service or @tower_service//:tower_service.
"""

_PIN = Label("//third_party/tower_service:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/tower_service/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/tower_service/pin.json: field %r must be a string" % field)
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
        fail("third_party/tower_service/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/tower_service/pin.json: tower_service is a source-only pin")
    if "binary" in pin:
        fail("third_party/tower_service/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/tower_service/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/tower_service/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/tower_service/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/tower_service/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/tower_service/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/tower_service/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/tower_service/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/tower_service/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "tower_service",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_name = "tower_service",
    edition = "2018",
    rustc_flags = [
        "--cap-lints=allow",
        "--check-cfg=cfg(test)",
    ],
    version = "%s",
)
""" % (version,)

def _tower_service_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(version))
_tower_service_archive = repository_rule(
    implementation = _tower_service_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the tower_service crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _tower_service_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _tower_service_archive(
                name = tag.name,
                pin = tag.pin,
            )

tower_service = module_extension(
    implementation = _tower_service_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
