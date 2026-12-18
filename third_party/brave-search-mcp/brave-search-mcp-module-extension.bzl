"""Module extension for the pinned brave-search-mcp-server source dependency.

pin.json is the single source of truth for the base npm tarball and the
complete runtime dependency closure (URL, lowercase SHA-256, and node_modules
destination for every package). The extension downloads and verifies each
tarball at fetch time, extracts the package trees under node_modules, and
generates the external repository's BUILD.bazel from code. No npm, bun, or any
other package manager runs during fetch, build, or runtime.

Consumers wire this into MODULE.bazel:

       brave_search_mcp = use_extension(
           "//third_party/brave-search-mcp:brave-search-mcp-module-extension.bzl",
           "brave_search_mcp",
       )
       brave_search_mcp.archive(name = "brave_search_mcp")
       use_repo(brave_search_mcp, "brave_search_mcp")
"""

_PIN = Label("//third_party/brave-search-mcp:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/brave-search-mcp/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/brave-search-mcp/pin.json: field %r must be a string" % field)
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
        fail("third_party/brave-search-mcp/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _check_relative(label, value):
    if type(value) != "string" or value == "":
        fail("third_party/brave-search-mcp/pin.json: %s must be a non-empty string" % label)
    if value.startswith("/") or "\\" in value:
        fail("third_party/brave-search-mcp/pin.json: %s %r must be a relative POSIX path" % (label, value))
    for part in value.split("/"):
        if part == ".." or part == "" or part == ".":
            fail("third_party/brave-search-mcp/pin.json: %s %r has an invalid path component" % (label, value))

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
        "output",
    ]:
        _require(pin, field)

    if pin.get("source_only") != True:
        fail("third_party/brave-search-mcp/pin.json: source_only must be true")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/brave-search-mcp/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/brave-search-mcp/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    _check_relative("strip_prefix", pin["strip_prefix"])
    _check_relative("base_dest", pin["base_dest"])
    _check_relative("entry_point", pin["entry_point"])
    _check_relative("output", pin["output"])

    if len(pin["output"].split("/")) != 1:
        fail("third_party/brave-search-mcp/pin.json: output %r must be a plain filename" % pin["output"])
    if not pin["base_dest"].startswith("node_modules/"):
        fail("third_party/brave-search-mcp/pin.json: base_dest %r must be under node_modules/" % pin["base_dest"])
    if not pin["entry_point"].startswith(pin["base_dest"] + "/"):
        fail("third_party/brave-search-mcp/pin.json: entry_point %r must live under base_dest %r" % (pin["entry_point"], pin["base_dest"]))

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/brave-search-mcp/pin.json: files must be a non-empty list")

    seen_dests = {}
    for entry in files:
        if type(entry) != "dict":
            fail("third_party/brave-search-mcp/pin.json: files entries must be objects")
        for field in ["name", "version", "url", "sha256", "dest"]:
            _require(entry, field)
        if not entry["url"].startswith("https://"):
            fail("third_party/brave-search-mcp/pin.json: files[].url %r is not https" % entry["url"])
        _check_sha("files[].sha256", entry["sha256"])
        _check_relative("files[].dest", entry["dest"])
        if not entry["dest"].startswith("node_modules/"):
            fail("third_party/brave-search-mcp/pin.json: files[].dest %r must be under node_modules/" % entry["dest"])
        if entry["dest"] in seen_dests:
            fail("third_party/brave-search-mcp/pin.json: duplicate files[].dest %r" % entry["dest"])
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

def _brave_search_mcp_archive_impl(ctx):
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
        fail("third_party/brave-search-mcp: pinned entry_point %r is missing after extraction" % pin["entry_point"])

    ctx.template("LICENSE", ctx.attr.license)
    ctx.template("NOTICE", ctx.attr.notice)
    ctx.template("THIRD_PARTY_NOTICES", ctx.attr.third_party_notices)

    ctx.file("BUILD.bazel", _render_build_file())

_brave_search_mcp_archive = repository_rule(
    implementation = _brave_search_mcp_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "license": attr.label(
            default = Label("//third_party/brave-search-mcp:LICENSE"),
            allow_single_file = True,
        ),
        "notice": attr.label(
            default = Label("//third_party/brave-search-mcp:NOTICE"),
            allow_single_file = True,
        ),
        "third_party_notices": attr.label(
            default = Label("//third_party/brave-search-mcp:THIRD_PARTY_NOTICES"),
            allow_single_file = True,
        ),
    },
    doc = "Fetches the pinned base tarball and full runtime dependency closure, verifies each SHA-256, and generates BUILD.bazel.",
)

def _brave_search_mcp_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _brave_search_mcp_archive(
                name = tag.name,
                pin = tag.pin,
            )

brave_search_mcp = module_extension(
    implementation = _brave_search_mcp_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
