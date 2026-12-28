"""Module extension for the pinned Magic Context dashboard source archive.

third_party/magic-context-dashboard/pin.json is the single source of truth for
the commit archive URL, sha256, and strip_prefix. The extension downloads the
pinned GitHub source archive, strips its top-level directory, and generates an
external repository that exposes the untouched source tree as `tree` without
building any upstream workstation features.
"""

load(":magic-context-dashboard-npm.bzl", "dashboard_npm")
load(":magic-context-dashboard-serve.bzl", "dashboard_serve")
_PIN = Label("//third_party/magic-context-dashboard:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/magic-context-dashboard/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/magic-context-dashboard/pin.json: field %r must be a string" % field)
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
        fail("third_party/magic-context-dashboard/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/magic-context-dashboard/pin.json: magic-context-dashboard is a source-only pin")
    if "binary" in pin:
        fail("third_party/magic-context-dashboard/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/magic-context-dashboard/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/magic-context-dashboard/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/magic-context-dashboard/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/magic-context-dashboard/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/magic-context-dashboard/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/magic-context-dashboard/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/magic-context-dashboard/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/magic-context-dashboard/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "tree",
    srcs = glob(["**", ".*/**"], exclude = ["BUILD.bazel"], allow_empty = True),
)

filegroup(
    name = "frontend_source",
    srcs = glob(
        [
            "assets/magic-context.schema.json",
            "bun.lock",
            "packages/dashboard/**",
            "packages/plugin/src/shared/prompt-surface-runtime.ts",
            "packages/plugin/src/tools/light-descriptions.ts",
            "packages/plugin/src/tools/*/tools.ts",
            "packages/plugin/src/tools/*/constants.ts",
        ],
        allow_empty = False,
    ),
)
"""

def _magic_context_dashboard_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file())

_magic_context_dashboard_archive = repository_rule(
    implementation = _magic_context_dashboard_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the pinned Magic Context dashboard source archive.",
)

def _magic_context_dashboard_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _magic_context_dashboard_archive(
                name = tag.name,
                pin = tag.pin,
            )
        for tag in mod.tags.npm:
            dashboard_npm(
                name = tag.name,
                npm_manifest = tag.npm_manifest,
            )
        for tag in mod.tags.serve:
            dashboard_serve(
                name = tag.name,
                pin = tag.pin,
            )

magic_context_dashboard = module_extension(
    implementation = _magic_context_dashboard_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
        "npm": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "npm_manifest": attr.label(default = Label("//third_party/magic-context-dashboard:npm.lock.json"), allow_single_file = True),
            },
        ),
        "serve": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
