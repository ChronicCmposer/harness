"""Module extension for the pinned Bun redistributable binary.

pin.json is the single source of truth for Bun's version, release archive URL,
sha256, owner_repo, asset, archive binary path, binary_sha256, and
strip_prefix. The extension downloads the pinned glibc linux/aarch64 zip,
verifies the archive sha256, extracts it with Bazel-native APIs, re-downloads
the extracted binary from its local file URL so Bazel verifies binary_sha256,
removes the intermediate archive/tree, and generates the external repo's
BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       bun = use_extension(
           "//third_party/bun:bun-module-extension.bzl",
           "bun",
       )
       bun.archive(name = "bun")
       use_repo(bun, "bun")

Consumers then depend on //third_party/bun:bun_bin or resolve the registered
Bun toolchain recorded against //third_party/bun:toolchain_type.
"""

_PIN = Label("//third_party/bun:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_BINARY_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/bun/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/bun/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary_sha256", "strip_prefix"]:
        _require(pin, field)

    if pin.get("source_only", False) != False:
        fail("third_party/bun/pin.json: bun is a binary pin, not source_only")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/bun/pin.json: upstream %r is not https" % pin["upstream"])

    for field in ["sha256", "binary_sha256"]:
        digest = pin[field]
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/bun/pin.json: %s %r is not 64 lowercase hex digits" % (field, digest))

    upstream_basename = _upstream_basename(pin["upstream"])
    if pin["asset"] != upstream_basename:
        fail("third_party/bun/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    strip_prefix = pin["strip_prefix"]
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/bun/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == ".." or part == "" or part == ".":
            fail("third_party/bun/pin.json: strip_prefix %r has an invalid path component" % strip_prefix)

    return pin

def _validate_binary(pin):
    binary = pin.get("binary", pin["name"])
    if type(binary) != "string":
        fail("third_party/bun/pin.json: binary must be a string")
    if binary in ("", ".", ".."):
        fail("third_party/bun/pin.json: binary %r must not be empty, '.' or '..'" % binary)
    if binary.startswith("-"):
        fail("third_party/bun/pin.json: binary %r must not start with '-'" % binary)
    for ch in binary.elems():
        if ch not in _BINARY_CHARS:
            fail("third_party/bun/pin.json: binary %r may contain only [A-Za-z0-9._-]" % binary)
    return binary

def _render_build_file(binary):
    return """load("@bazel_skylib//rules:native_binary.bzl", "native_binary")

package(default_visibility = ["//visibility:private"])

native_binary(
    name = "bun_bin",
    src = "%s",
    out = "%s",
    visibility = ["//visibility:public"],
)
""" % (binary, binary)

def _bun_archive_impl(ctx):
    pin = _parse_pin(ctx)
    binary = _validate_binary(pin)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = "",
    )

    archive_binary = pin["strip_prefix"] + "/" + binary
    if not ctx.path(archive_binary).exists:
        fail(
            "third_party/bun: expected archive binary %r does not exist after extraction" % archive_binary,
        )

    ctx.download(
        url = "file://" + str(ctx.path(archive_binary)),
        sha256 = pin["binary_sha256"],
        output = binary,
        executable = True,
    )

    ctx.delete(pin["strip_prefix"])

    ctx.file("BUILD.bazel", _render_build_file(binary))

_bun_archive = repository_rule(
    implementation = _bun_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads and verifies the Bun archive pinned in pin.json and generates BUILD.bazel.",
)

def _bun_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _bun_archive(
                name = tag.name,
                pin = tag.pin,
            )

bun = module_extension(
    implementation = _bun_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
