"""Module extension for the pinned openssl_rs Rust crate source archive.

third_party/openssl_rs/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       openssl_rs = use_extension(
           "//third_party/openssl_rs:openssl_rs-module-extension.bzl",
           "openssl_rs",
       )
       openssl_rs.archive(name = "openssl_rs")
       use_repo(openssl_rs, "openssl_rs")

Consumers then depend on //third_party/openssl_rs:openssl_rs or @openssl_rs//:openssl_rs.
"""

_PIN = Label("//third_party/openssl_rs:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/openssl_rs/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/openssl_rs/pin.json: field %r must be a string" % field)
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
        fail("third_party/openssl_rs/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/openssl_rs/pin.json: openssl_rs is a source-only pin")
    if "binary" in pin:
        fail("third_party/openssl_rs/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/openssl_rs/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/openssl_rs/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/openssl_rs/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/openssl_rs/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/openssl_rs/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/openssl_rs/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/openssl_rs/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/openssl_rs/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "openssl_rs",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_name = "openssl",
    edition = "2021",
    rustc_flags = [
        "--cap-lints=allow",
        '--check-cfg=cfg(feature, values("aws-lc","aws-lc-fips","bindgen","default","unstable_boringssl","v101","v102","v110","v111","vendored"))',
        "--check-cfg=cfg(test)",
        "--cfg",
        "openssl",
        "--cfg",
        "ossl101",
        "--cfg",
        "ossl102",
        "--cfg",
        "ossl110",
        "--cfg",
        "ossl110g",
        "--cfg",
        "ossl110h",
        "--cfg",
        "ossl111",
        "--cfg",
        "ossl111d",
        "--cfg",
        "ossl300",
        "--cfg",
        "ossl310",
        "--cfg",
        "ossl320",
        "--cfg",
        "ossl330",
        "--cfg",
        "ossl340",
        "--cfg",
        "ossl350",
        "--cfg",
        "ossl400",
        "--cfg",
        "ossl410",
    ],
    deps = [
        "@bitflags//:bitflags",
        "@cfg_if//:cfg_if",
        "@openssl_sys//:openssl_sys",
        "@foreign_types//:foreign_types",
        "@libc//:libc",
        "@openssl_macros//:openssl_macros",
    ],
    aliases = {
        "@openssl_sys//:openssl_sys": "ffi",
    },
    version = "%s",
)
""" % (version,)

def _openssl_rs_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(version))
_openssl_rs_archive = repository_rule(
    implementation = _openssl_rs_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the openssl_rs crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _openssl_rs_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _openssl_rs_archive(
                name = tag.name,
                pin = tag.pin,
            )

openssl_rs = module_extension(
    implementation = _openssl_rs_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
