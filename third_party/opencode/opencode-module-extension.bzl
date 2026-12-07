"""Module extension for the pinned opencode release archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, and binary_sha256. The extension downloads that archive, strips
the conventional "<name>-<version>" prefix (or the pin's strip_prefix when
present), and generates the external repo's BUILD.bazel from code.

To use this as a starting point:

1. Copy third_party/template to third_party/opencode.
2. Fill in pin.json and keep the generated BUILD in
   opencode-module-extension.bzl in sync with the upstream layout.
3. In MODULE.bazel:

       opencode = use_extension(
           "//third_party/opencode:opencode-module-extension.bzl",
           "opencode",
       )
       opencode.archive(name = "opencode")
       use_repo(opencode, "opencode")

Consumers then depend on @opencode//:opencode_bin.
"""

_PIN = Label("//third_party/opencode:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_WHITESPACE = " \t\r\n"
_BINARY_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/opencode/pin.json: missing required field %r" % field)
    return value

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/opencode/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/opencode/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/opencode/pin.json: sha256 %r is not lowercase hex" % sha256)

    binary_sha256 = pin["binary_sha256"]
    if len(binary_sha256) != 64:
        fail("third_party/opencode/pin.json: binary_sha256 %r is not 64 hex digits" % binary_sha256)
    if not _is_lower_hex(binary_sha256):
        fail("third_party/opencode/pin.json: binary_sha256 %r is not lowercase hex" % binary_sha256)

    return pin

def _validate_binary(pin):
    binary = pin.get("binary", pin["name"])
    if type(binary) != "string":
        fail("third_party/opencode/pin.json: binary must be a string")
    if binary in ("", ".", ".."):
        fail("third_party/opencode/pin.json: binary %r must not be empty, '.' or '..'" % binary)
    if binary.startswith("-"):
        fail("third_party/opencode/pin.json: binary %r must not start with '-'" % binary)
    for ch in binary.elems():
        if ch not in _BINARY_CHARS:
            fail("third_party/opencode/pin.json: binary %r may contain only [A-Za-z0-9._-]" % binary)
    return binary

def _render_build_file(binary):
    return """load("@bazel_skylib//rules:native_binary.bzl", "native_binary")

package(default_visibility = ["//visibility:private"])

native_binary(
    name = "opencode_bin",
    src = "%s",
    out = "%s",
    env = {
        "OPENCODE_DISABLE_AUTOUPDATE": "true",
        "DO_NOT_TRACK": "1",
    },
    visibility = ["//visibility:public"],
)
""" % (binary, binary)

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _first_token(value):
    for index, character in enumerate(value.elems()):
        if character in _WHITESPACE:
            return value[:index]
    return value

def _sha256_of(ctx, path):
    if not ctx.path(path).exists:
        fail(
            ("third_party/opencode: expected extracted binary %r does not exist; " +
             "check pin.json name/strip_prefix and the archive contents") % path,
        )
    for command in (["sha256sum", path], ["shasum", "-a", "256", path]):
        result = ctx.execute(command)
        if result.return_code != 0:
            continue
        output = result.stdout.strip()
        if output == "":
            fail("third_party/opencode: hashing tool produced no output for %r" % path)
        digest = _first_token(output)
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/opencode: hashing tool returned malformed digest %r for %r" % (digest, path))
        return digest
    fail("third_party/opencode: unable to compute sha256 of %r" % path)

def _opencode_archive_impl(ctx):
    pin = _parse_pin(ctx)
    binary = _validate_binary(pin)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin.get("strip_prefix", pin["name"] + "-" + pin["version"]),
    )

    actual_sha256 = _sha256_of(ctx, binary)
    if actual_sha256 != pin["binary_sha256"]:
        fail(
            "third_party/opencode: binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary,
                pin["binary_sha256"],
                actual_sha256,
            ),
        )

    ctx.file("BUILD.bazel", _render_build_file(binary))

_opencode_archive = repository_rule(
    implementation = _opencode_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the archive pinned in pin.json and generates BUILD.bazel.",
)

def _opencode_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _opencode_archive(
                name = tag.name,
                pin = tag.pin,
            )

opencode = module_extension(
    implementation = _opencode_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
