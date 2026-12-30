"""Module extension for the pinned tokio_native_tls Rust crate source archive.

third_party/tokio_native_tls/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       tokio_native_tls = use_extension(
           "//third_party/tokio_native_tls:tokio_native_tls-module-extension.bzl",
           "tokio_native_tls",
       )
       tokio_native_tls.archive(name = "tokio_native_tls")
       use_repo(tokio_native_tls, "tokio_native_tls")

Consumers then depend on //third_party/tokio_native_tls:tokio_native_tls or @tokio_native_tls//:tokio_native_tls.
"""

_PIN = Label("//third_party/tokio_native_tls:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/tokio_native_tls/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/tokio_native_tls/pin.json: field %r must be a string" % field)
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
        fail("third_party/tokio_native_tls/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/tokio_native_tls/pin.json: tokio_native_tls is a source-only pin")
    if "binary" in pin:
        fail("third_party/tokio_native_tls/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/tokio_native_tls/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/tokio_native_tls/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/tokio_native_tls/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/tokio_native_tls/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/tokio_native_tls/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/tokio_native_tls/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/tokio_native_tls/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/tokio_native_tls/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "tokio_native_tls",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_name = "tokio_native_tls",
    edition = "2018",
    rustc_flags = [
        "--cap-lints=allow",
        '--check-cfg=cfg(feature, values("vendored"))',
        "--check-cfg=cfg(test)",
    ],
    deps = [
        "@native_tls//:native_tls",
        "@tokio//:tokio",
    ],
    version = "%s",
)
""" % (version,)

def _tokio_native_tls_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(version))
_tokio_native_tls_archive = repository_rule(
    implementation = _tokio_native_tls_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the tokio_native_tls crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _tokio_native_tls_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _tokio_native_tls_archive(
                name = tag.name,
                pin = tag.pin,
            )

tokio_native_tls = module_extension(
    implementation = _tokio_native_tls_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
