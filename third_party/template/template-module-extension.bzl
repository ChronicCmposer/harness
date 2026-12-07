"""Module extension template for a pinned third-party archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, and binary_sha256. The extension downloads that archive, strips
the conventional "<name>-<version>" prefix, and generates the external repo's
BUILD.bazel from code.

To use this as a starting point:

1. Copy third_party/template to third_party/<name>.
2. Fill in pin.json and keep the generated BUILD in
   <name>-module-extension.bzl in sync with the upstream layout.
3. In MODULE.bazel:

       template = use_extension(
           "//third_party/template:template-module-extension.bzl",
           "template",
       )
       template.archive(name = "template")
       use_repo(template, "template")

Consumers then depend on @template//:template.
"""

_PIN = Label("//third_party/template:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/template/pin.json: missing required field %r" % field)
    return value

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/template/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/template/pin.json: sha256 %r is not 64 hex digits" % sha256)
    for ch in sha256.elems():
        if ch not in _HEX_DIGITS:
            fail("third_party/template/pin.json: sha256 %r is not lowercase hex" % sha256)

    binary_sha256 = pin["binary_sha256"]
    if len(binary_sha256) != 64:
        fail("third_party/template/pin.json: binary_sha256 %r is not 64 hex digits" % binary_sha256)
    for ch in binary_sha256.elems():
        if ch not in _HEX_DIGITS:
            fail("third_party/template/pin.json: binary_sha256 %r is not lowercase hex" % binary_sha256)

    return pin

def _render_build_file():
    return """load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

cc_library(
    name = "template",
    srcs = ["src/template.c"],
    hdrs = ["include/template.h"],
    includes = ["include"],
    copts = ["-std=gnu11"],
)
"""

def _template_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin.get("strip_prefix", pin["name"] + "-" + pin["version"]),
    )
    ctx.file("BUILD.bazel", _render_build_file())

_template_archive = repository_rule(
    implementation = _template_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the archive pinned in pin.json and generates BUILD.bazel.",
)

def _template_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _template_archive(
                name = tag.name,
                pin = tag.pin,
            )

template = module_extension(
    implementation = _template_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
