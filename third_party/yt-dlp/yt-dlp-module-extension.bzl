"""Module extension for the pinned yt-dlp source distribution.

pin.json is the single source of truth for the distribution's name, version,
URL, sha256, asset, strip_prefix, and source-only marker. The extension
downloads the PyPI sdist, verifies it against the pinned sha256, retains only
the core `yt_dlp` Python package tree, and generates the external repo's
BUILD.bazel from code. No optional extras are included.

Consumers wire this into MODULE.bazel:

       yt_dlp = use_extension(
           "//third_party/yt-dlp:yt-dlp-module-extension.bzl",
           "yt_dlp",
       )
       yt_dlp.archive(name = "yt_dlp")
       use_repo(yt_dlp, "yt_dlp")

Consumers then depend on //third_party/yt-dlp:yt_dlp_runtime_tar or
@yt_dlp//:yt_dlp.
"""

_PIN = Label("//third_party/yt-dlp:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/yt-dlp/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/yt-dlp/pin.json: field %r must be a string" % field)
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

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "strip_prefix"]:
        _require(pin, field)

    if pin["source_only"] != True:
        fail("third_party/yt-dlp/pin.json: source_only must be true")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/yt-dlp/pin.json: upstream %r is not https" % pin["upstream"])

    if not _is_lower_hex(pin["sha256"]) or len(pin["sha256"]) != 64:
        fail("third_party/yt-dlp/pin.json: sha256 %r is not 64 lowercase hex digits" % pin["sha256"])

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/yt-dlp/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    strip_prefix = pin["strip_prefix"]
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/yt-dlp/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/yt-dlp/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _prune_to_package(ctx):
    root = ctx.path(".")
    for entry in root.readdir():
        if entry.basename != "yt_dlp":
            ctx.delete(entry)
    if not ctx.path("yt_dlp").is_dir:
        fail("third_party/yt-dlp: expected top-level yt_dlp package directory after extraction")

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "yt_dlp",
    srcs = glob(["yt_dlp/**"]),
    visibility = ["//visibility:public"],
)
"""

def _yt_dlp_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )

    _prune_to_package(ctx)
    ctx.file("BUILD.bazel", _render_build_file())

_yt_dlp_archive = repository_rule(
    implementation = _yt_dlp_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the source distribution pinned in pin.json and generates BUILD.bazel.",
)

def _yt_dlp_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _yt_dlp_archive(
                name = tag.name,
                pin = tag.pin,
            )

yt_dlp = module_extension(
    implementation = _yt_dlp_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
