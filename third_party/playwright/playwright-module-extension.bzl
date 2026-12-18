"""Module extension for the pinned Playwright npm client packages.

pin.json is the single source of truth for the `playwright@1.65.1` and
`playwright-core@1.65.1` tarballs (URL, lowercase SHA-256, node_modules
destination, and entry point for each). The extension downloads and verifies
each tarball at fetch time, extracts the package trees under node_modules, and
generates the external repository's BUILD.bazel from code. No npm, bun, or any
other package manager runs during fetch, build, or runtime.

Consumers wire this into MODULE.bazel:

       playwright = use_extension(
           "//third_party/playwright:playwright-module-extension.bzl",
           "playwright",
       )
       playwright.archive(name = "playwright")
       use_repo(playwright, "playwright")
"""

_PIN = Label("//third_party/playwright:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/playwright/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/playwright/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _check_sha(field, value):
    if len(value) != 64 or not _is_lower_hex(value):
        fail("third_party/playwright/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _check_relative(label, value):
    if type(value) != "string" or value == "":
        fail("third_party/playwright/pin.json: %s must be a non-empty string" % label)
    if value.startswith("/") or "\\" in value:
        fail("third_party/playwright/pin.json: %s %r must be a relative POSIX path" % (label, value))
    for part in value.split("/"):
        if part == ".." or part == "" or part == ".":
            fail("third_party/playwright/pin.json: %s %r has an invalid path component" % (label, value))

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in [
        "name",
        "version",
        "upstream",
        "sha256",
        "owner_repo",
        "asset",
        "strip_prefix",
        "base_dest",
        "entry_point",
    ]:
        _require(pin, field)

    if pin.get("source_only") != True:
        fail("third_party/playwright/pin.json: source_only must be true")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/playwright/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/playwright/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    _check_relative("strip_prefix", pin["strip_prefix"])
    _check_relative("base_dest", pin["base_dest"])
    _check_relative("entry_point", pin["entry_point"])

    if not pin["base_dest"].startswith("node_modules/"):
        fail("third_party/playwright/pin.json: base_dest %r must be under node_modules/" % pin["base_dest"])
    if not pin["entry_point"].startswith(pin["base_dest"] + "/"):
        fail(
            "third_party/playwright/pin.json: entry_point %r must live under base_dest %r" % (
                pin["entry_point"],
                pin["base_dest"],
            ),
        )

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/playwright/pin.json: files must be a non-empty list")

    seen_dests = {}
    for entry in files:
        if type(entry) != "dict":
            fail("third_party/playwright/pin.json: files entries must be objects")
        for field in ["name", "version", "url", "sha256", "dest", "entry_point"]:
            _require(entry, field)
        if not entry["url"].startswith("https://"):
            fail("third_party/playwright/pin.json: files[].url %r is not https" % entry["url"])
        _check_sha("files[].sha256", entry["sha256"])
        _check_relative("files[].dest", entry["dest"])
        _check_relative("files[].entry_point", entry["entry_point"])
        if not entry["dest"].startswith("node_modules/"):
            fail("third_party/playwright/pin.json: files[].dest %r must be under node_modules/" % entry["dest"])
        if not entry["entry_point"].startswith(entry["dest"] + "/"):
            fail(
                "third_party/playwright/pin.json: files[].entry_point %r must live under dest %r" % (
                    entry["entry_point"],
                    entry["dest"],
                ),
            )
        if entry["dest"] in seen_dests:
            fail("third_party/playwright/pin.json: duplicate files[].dest %r" % entry["dest"])
        seen_dests[entry["dest"]] = True

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "sources",
    srcs = glob(["node_modules/**"], allow_empty = False),
    visibility = ["//visibility:public"],
)
"""

def _playwright_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        output = pin["base_dest"],
    )

    for entry in pin["files"]:
        ctx.download_and_extract(
            url = entry["url"],
            sha256 = entry["sha256"],
            stripPrefix = "package",
            output = entry["dest"],
        )

    if not ctx.path(pin["entry_point"]).exists:
        fail("third_party/playwright: pinned entry_point %r is missing after extraction" % pin["entry_point"])
    for entry in pin["files"]:
        if not ctx.path(entry["entry_point"]).exists:
            fail("third_party/playwright: pinned entry_point %r is missing after extraction" % entry["entry_point"])

    ctx.template("LICENSE", ctx.attr.license)
    ctx.template("NOTICE", ctx.attr.notice)
    ctx.template("THIRD_PARTY_NOTICES", ctx.attr.third_party_notices)

    ctx.file("BUILD.bazel", _render_build_file())

_playwright_archive = repository_rule(
    implementation = _playwright_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "license": attr.label(
            default = Label("//third_party/playwright:LICENSE"),
            allow_single_file = True,
        ),
        "notice": attr.label(
            default = Label("//third_party/playwright:NOTICE"),
            allow_single_file = True,
        ),
        "third_party_notices": attr.label(
            default = Label("//third_party/playwright:THIRD_PARTY_NOTICES"),
            allow_single_file = True,
        ),
    },
    doc = "Fetches the pinned Playwright client tarballs, verifies each SHA-256, and generates BUILD.bazel.",
)

def _playwright_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _playwright_archive(
                name = tag.name,
                pin = tag.pin,
            )

playwright = module_extension(
    implementation = _playwright_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
