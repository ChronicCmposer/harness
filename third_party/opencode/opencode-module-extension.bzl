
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

    for field in ["name", "version", "upstream", "sha256", "asset", "binary_sha256", "stripped_binary_sha256"]:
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

    stripped_binary_sha256 = pin["stripped_binary_sha256"]
    if len(stripped_binary_sha256) != 64:
        fail("third_party/opencode/pin.json: stripped_binary_sha256 %r is not 64 hex digits" % stripped_binary_sha256)
    if not _is_lower_hex(stripped_binary_sha256):
        fail("third_party/opencode/pin.json: stripped_binary_sha256 %r is not lowercase hex" % stripped_binary_sha256)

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

def _strip_tool_path(ctx):
    tool_path = ctx.path(ctx.attr.strip_tool)
    if tool_path.exists:
        return tool_path
    package = ctx.attr.strip_tool.package
    target = ctx.attr.strip_tool.name
    wrapper = ctx.read(Label("//%s:BUILD.bazel" % package))
    name_marker = 'name = "%s"' % target
    name_at = wrapper.find(name_marker)
    if name_at < 0:
        fail(
            "third_party/opencode: strip_tool %r is not a file and has no alias declaration" %
            ctx.attr.strip_tool,
        )
    actual_marker = 'actual = "'
    actual_at = wrapper.find(actual_marker, name_at)
    if actual_at < 0:
        fail(
            "third_party/opencode: strip_tool alias %r has no actual target" %
            ctx.attr.strip_tool,
        )
    actual_start = actual_at + len(actual_marker)
    actual_end = wrapper.find('"', actual_start)
    if actual_end < 0:
        fail(
            "third_party/opencode: strip_tool alias %r has a malformed actual target" %
            ctx.attr.strip_tool,
        )
    resolved = ctx.path(Label(wrapper[actual_start:actual_end]))
    if not resolved.exists:
        fail(
            "third_party/opencode: resolved strip_tool %r does not exist" %
            wrapper[actual_start:actual_end],
        )
    return resolved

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

    strip_result = ctx.execute([
        str(_strip_tool_path(ctx)),
        "--strip-all",
        str(ctx.path(binary)),
    ])
    if strip_result.return_code != 0:
        fail(
            "third_party/opencode: llvm-strip failed for %r: %s" % (
                binary,
                strip_result.stderr,
            ),
        )

    stripped_sha256 = _sha256_of(ctx, binary)
    if stripped_sha256 != pin["stripped_binary_sha256"]:
        fail(
            "third_party/opencode: stripped_binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary,
                pin["stripped_binary_sha256"],
                stripped_sha256,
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
        "strip_tool": attr.label(
            default = Label("//third_party/llvm-strip:strip"),
            allow_single_file = True,
        ),
    },
    doc = "Fetches the archive pinned in pin.json, verifies and strips the binary, and generates BUILD.bazel.",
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
