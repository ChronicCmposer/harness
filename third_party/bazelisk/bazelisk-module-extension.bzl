"""Module extension for the pinned bazelisk release binary.

pin.json is the single source of truth for the binary's name, version, URL,
sha256, asset, and binary_sha256. Bazelisk publishes raw executables (not
archives), so the extension downloads the pinned file directly, verifies it as
it lands, and generates the external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel (one archive tag per platform pin):

       bazelisk = use_extension(
           "//third_party/bazelisk:bazelisk-module-extension.bzl",
           "bazelisk",
       )
       bazelisk.archive(name = "bazelisk_linux_aarch64")
       use_repo(bazelisk, "bazelisk_linux_aarch64")

Consumers then depend on //third_party/bazelisk:bazelisk;
@bazelisk_linux_aarch64//:bazelisk_bin is an implementation detail.
"""

_PIN = Label("//third_party/bazelisk:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/bazelisk/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/bazelisk/pin.json: field %r must be a string" % field)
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

    for field in ["name", "version", "upstream", "sha256", "asset", "binary", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/bazelisk/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/bazelisk/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/bazelisk/pin.json: sha256 %r is not lowercase hex" % sha256)

    binary_sha256 = pin["binary_sha256"]
    if len(binary_sha256) != 64:
        fail("third_party/bazelisk/pin.json: binary_sha256 %r is not 64 hex digits" % binary_sha256)
    if not _is_lower_hex(binary_sha256):
        fail("third_party/bazelisk/pin.json: binary_sha256 %r is not lowercase hex" % binary_sha256)

    if sha256 != binary_sha256:
        fail(
            "third_party/bazelisk/pin.json: sha256 %r must equal binary_sha256 %r for a raw binary" % (
                sha256,
                binary_sha256,
            ),
        )

    binary = pin["binary"]
    if "/" in binary or "\\" in binary:
        fail("third_party/bazelisk/pin.json: binary %r must be a bare filename" % binary)
    if binary != pin["asset"]:
        fail("third_party/bazelisk/pin.json: binary %r must equal asset %r" % (binary, pin["asset"]))

    upstream_basename = pin["upstream"].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/bazelisk/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    return pin

def _render_build_file(binary):
    return """load("@bazel_skylib//rules:native_binary.bzl", "native_binary")

package(default_visibility = ["//visibility:private"])

native_binary(
    name = "bazelisk_bin",
    src = "%s",
    out = "%s",
    visibility = ["//visibility:public"],
)
""" % (binary, binary)

def _bazelisk_archive_impl(ctx):
    pin = _parse_pin(ctx)
    binary = pin["binary"]

    ctx.download(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        output = binary,
        executable = True,
    )
    ctx.file("BUILD.bazel", _render_build_file(binary))

_bazelisk_archive = repository_rule(
    implementation = _bazelisk_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the raw binary pinned in pin.json and generates BUILD.bazel.",
)

def _bazelisk_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _bazelisk_archive(
                name = tag.name,
                pin = tag.pin,
            )

bazelisk = module_extension(
    implementation = _bazelisk_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
