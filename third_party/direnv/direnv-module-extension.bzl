"""Module extension for the pinned direnv prebuilt binary.

pin.json is the single source of truth for the release's name, version, URL,
sha256, asset, and binary_sha256. direnv is a Go program; reproducing it with
go_repository would add its module graph to the build for one small CLI.
Following the repo's prebuilt-binary convention (see third_party/nativelink),
this extension downloads the official `direnv.linux-arm64` static release
asset, verifies its sha256, and generates a `native_binary` target.

Consumers wire this into MODULE.bazel:

       direnv = use_extension(
           "//third_party/direnv:direnv-module-extension.bzl",
           "direnv",
       )
       direnv.archive(name = "direnv")
       use_repo(direnv, "direnv")

Consumers then depend on //third_party/direnv:direnv; @direnv//:direnv_bin is
an implementation detail.
"""

_PIN = Label("//third_party/direnv:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_WHITESPACE = " \t\r\n"
_BINARY_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/direnv/pin.json: missing required field %r" % field)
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

    for field in ["name", "version", "upstream", "sha256", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/direnv/pin.json: upstream %r is not https" % pin["upstream"])

    for field in ["sha256", "binary_sha256"]:
        digest = pin[field]
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/direnv/pin.json: %s %r is not 64 lowercase hex digits" % (field, digest))

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/direnv/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    return pin

def _validate_binary(pin):
    binary = pin.get("binary", pin["name"])
    if type(binary) != "string":
        fail("third_party/direnv/pin.json: binary must be a string")
    if binary in ("", ".", ".."):
        fail("third_party/direnv/pin.json: binary %r must not be empty, '.' or '..'" % binary)
    if binary.startswith("-"):
        fail("third_party/direnv/pin.json: binary %r must not start with '-'" % binary)
    for ch in binary.elems():
        if ch not in _BINARY_CHARS:
            fail("third_party/direnv/pin.json: binary %r may contain only [A-Za-z0-9._-]" % binary)
    return binary

def _render_build_file(binary):
    return """load("@bazel_skylib//rules:native_binary.bzl", "native_binary")

package(default_visibility = ["//visibility:private"])

native_binary(
    name = "direnv_bin",
    src = "%s",
    out = "%s",
    visibility = ["//visibility:public"],
)
""" % (binary, binary)

def _first_token(value):
    for index, character in enumerate(value.elems()):
        if character in _WHITESPACE:
            return value[:index]
    return value

def _sha256_of(ctx, path):
    if not ctx.path(path).exists:
        fail("third_party/direnv: expected downloaded binary %r does not exist" % path)
    for command in (["sha256sum", path], ["shasum", "-a", "256", path]):
        result = ctx.execute(command)
        if result.return_code != 0:
            continue
        digest = _first_token(result.stdout.strip())
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/direnv: hashing tool returned malformed digest %r for %r" % (digest, path))
        return digest
    fail("third_party/direnv: unable to compute sha256 of %r" % path)

def _direnv_archive_impl(ctx):
    pin = _parse_pin(ctx)
    binary = _validate_binary(pin)

    ctx.download(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        output = binary,
        executable = True,
    )

    actual_sha256 = _sha256_of(ctx, binary)
    if actual_sha256 != pin["binary_sha256"]:
        fail(
            "third_party/direnv: binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary,
                pin["binary_sha256"],
                actual_sha256,
            ),
        )

    ctx.file("BUILD.bazel", _render_build_file(binary))

_direnv_archive = repository_rule(
    implementation = _direnv_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads the direnv release asset pinned in pin.json and generates BUILD.bazel.",
)

def _direnv_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _direnv_archive(
                name = tag.name,
                pin = tag.pin,
            )

direnv = module_extension(
    implementation = _direnv_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
