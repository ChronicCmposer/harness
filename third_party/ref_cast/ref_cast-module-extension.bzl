load("//third_party:pin_overlay.bzl", "render_overlay")

_PIN = Label("//third_party/ref_cast:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/ref_cast/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/ref_cast/pin.json: field %r must be a string" % field)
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
        fail("third_party/ref_cast/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/ref_cast/pin.json: ref_cast is a source-only pin")
    if "binary" in pin:
        fail("third_party/ref_cast/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/ref_cast/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/ref_cast/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/ref_cast/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/ref_cast/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/ref_cast/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/ref_cast/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/ref_cast/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/ref_cast/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "ref_cast",
    srcs = glob(["src/**/*.rs"]),
    crate_features = [],
    crate_name = "ref_cast",
    crate_root = "src/lib.rs",
    edition = "2021",
    rustc_flags = [
        '--check-cfg=cfg(no_intrinsic_type_name)',
        '--check-cfg=cfg(no_phantom_pinned)',
    ],
    version = "%s",
    deps = [
        "@ref_cast_impl//:ref_cast_impl",
    ],
)
""" % (version,)

def _ref_cast_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.patch(Label("//third_party/ref_cast:patches/ref_cast_private_include.patch"), strip = 1)
    content = ctx.read(Label("//third_party/ref_cast:overlays/private.rs"))
    rendered, problem = render_overlay(content, version, pin["name"], "third_party/ref_cast/overlays/private.rs", ["version_patch"])
    if problem != "":
        fail(problem)
    ctx.file("src/private_build.rs", rendered)
    ctx.file("BUILD.bazel", _render_build_file(pin["version"]))

_ref_cast_archive = repository_rule(
    implementation = _ref_cast_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
)

def _ref_cast_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _ref_cast_archive(
                name = tag.name,
                pin = tag.pin,
            )

ref_cast = module_extension(
    implementation = _ref_cast_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
