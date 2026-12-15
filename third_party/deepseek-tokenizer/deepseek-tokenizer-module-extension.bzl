"""Module extension for the pinned DeepSeek tokenizer source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, and strip_prefix. The extension downloads the
pinned GitHub archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

The generated BUILD exposes the pure-Python tokenizer as a py_library named
deepseek_tokenizer, with the tokenizer JSON data shipped alongside it, plus a
py_test for the upstream smoke test.

Consumers wire this into MODULE.bazel:

       deepseek_tokenizer = use_extension(
           "//third_party/deepseek-tokenizer:deepseek-tokenizer-module-extension.bzl",
           "deepseek_tokenizer",
       )
       deepseek_tokenizer.archive(name = "deepseek_tokenizer")
       use_repo(deepseek_tokenizer, "deepseek_tokenizer")

Consumers then depend on //third_party/deepseek-tokenizer:deepseek_tokenizer,
whose actual is @deepseek_tokenizer//:deepseek_tokenizer.
"""

_PIN = Label("//third_party/deepseek-tokenizer:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/deepseek-tokenizer/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/deepseek-tokenizer/pin.json: field %r must be a string" % field)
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

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset"]:
        _require(pin, field)

    if pin.get("source_only") != True:
        fail("third_party/deepseek-tokenizer/pin.json: source_only must be true")
    if "binary" in pin:
        fail("third_party/deepseek-tokenizer/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/deepseek-tokenizer/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/deepseek-tokenizer/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/deepseek-tokenizer/pin.json: sha256 %r is not lowercase hex" % sha256)

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail("third_party/deepseek-tokenizer/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], _upstream_basename(pin["upstream"])))

    strip_prefix = pin.get("strip_prefix")
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/deepseek-tokenizer/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/deepseek-tokenizer/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/deepseek-tokenizer/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file():
    return """load("@rules_python//python:py_library.bzl", "py_library")
load("@rules_python//python:py_test.bzl", "py_test")

package(default_visibility = ["//visibility:public"])

py_library(
    name = "deepseek_tokenizer",
    srcs = [
        "src/deepseek_tokenizer/__init__.py",
        "src/deepseek_tokenizer/py_tokenizer.py",
    ],
    data = glob(["src/deepseek_tokenizer/*.json"]),
    imports = ["src"],
)

py_test(
    name = "deepseek_tokenizer_test",
    srcs = ["tests/test_simple.py"],
    main = "tests/test_simple.py",
    deps = [":deepseek_tokenizer"],
)
"""

def _deepseek_tokenizer_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    ctx.file("BUILD.bazel", _render_build_file())

_deepseek_tokenizer_archive = repository_rule(
    implementation = _deepseek_tokenizer_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the source archive pinned in pin.json and generates BUILD.bazel.",
)

def _deepseek_tokenizer_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _deepseek_tokenizer_archive(
                name = tag.name,
                pin = tag.pin,
            )

deepseek_tokenizer = module_extension(
    implementation = _deepseek_tokenizer_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
