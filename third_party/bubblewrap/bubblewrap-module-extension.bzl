"""Module extension for the pinned bubblewrap test runtime.

Consumers wire this into MODULE.bazel:

       bubblewrap = use_extension(
           "//third_party/bubblewrap:bubblewrap-module-extension.bzl",
           "bubblewrap",
       )
       bubblewrap.archive(name = "bubblewrap")
       use_repo(bubblewrap, "bubblewrap")
"""

_PIN = Label("//third_party/bubblewrap:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_WHITESPACE = " \t\r\n"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/bubblewrap/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/bubblewrap/pin.json: field %r must be a string" % field)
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
        fail("third_party/bubblewrap/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_relative(field, value):
    if type(value) != "string" or value == "":
        fail("third_party/bubblewrap/pin.json: %s must be a non-empty string" % field)
    if value.startswith("/") or "\\" in value:
        fail("third_party/bubblewrap/pin.json: %s %r must be a relative POSIX path" % (field, value))
    for part in value.split("/"):
        if part == ".." or part == "" or part == ".":
            fail("third_party/bubblewrap/pin.json: %s %r has an invalid path component" % (field, value))

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in [
        "name",
        "version",
        "upstream",
        "sha256",
        "owner_repo",
        "asset",
        "binary_path",
        "binary_sha256",
        "stripped_binary_sha256",
        "strip_prefix",
    ]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/bubblewrap/pin.json: upstream %r is not https" % pin["upstream"])
    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/bubblewrap/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])
    _check_sha("stripped_binary_sha256", pin["stripped_binary_sha256"])
    _check_relative("binary_path", pin["binary_path"])
    _check_relative("strip_prefix", pin["strip_prefix"])

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/bubblewrap/pin.json: files must be a non-empty list")

    seen_dests = {}
    for entry in files:
        if type(entry) != "dict":
            fail("third_party/bubblewrap/pin.json: files entries must be objects")
        for field in ["package", "version", "url", "sha256", "dest"]:
            _require(entry, field)
        if not entry["url"].startswith("https://"):
            fail("third_party/bubblewrap/pin.json: files[].url %r is not https" % entry["url"])
        _check_sha("files[].sha256", entry["sha256"])
        _check_relative("files[].dest", entry["dest"])
        if entry["dest"] in seen_dests:
            fail("third_party/bubblewrap/pin.json: duplicate files[].dest %r" % entry["dest"])
        seen_dests[entry["dest"]] = True

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "runtime",
    srcs = [
        "usr/bin/bwrap",
        "lib/aarch64-linux-gnu/libcap.so.2",
        "lib/aarch64-linux-gnu/libcap.so.2.66",
        "lib/aarch64-linux-gnu/libpsx.so.2",
        "lib/aarch64-linux-gnu/libpsx.so.2.66",
        "lib/aarch64-linux-gnu/libselinux.so.1",
        "usr/lib/aarch64-linux-gnu/libpcre2-8.so.0",
        "usr/lib/aarch64-linux-gnu/libpcre2-8.so.0.11.2",
    ],
)
"""

def _first_token(value):
    for index, character in enumerate(value.elems()):
        if character in _WHITESPACE:
            return value[:index]
    return value

def _sha256_of(ctx, path):
    if not ctx.path(path).exists:
        fail("third_party/bubblewrap: expected extracted binary %r does not exist" % path)
    for command in (["sha256sum", path], ["shasum", "-a", "256", path]):
        result = ctx.execute(command)
        if result.return_code != 0:
            continue
        output = result.stdout.strip()
        if output == "":
            fail("third_party/bubblewrap: hashing tool produced no output for %r" % path)
        digest = _first_token(output)
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/bubblewrap: hashing tool returned malformed digest %r for %r" % (digest, path))
        return digest
    fail("third_party/bubblewrap: unable to compute sha256 of %r" % path)

def _extract_deb(ctx, deb, label):
    dpkg_deb = ctx.which("dpkg-deb")
    if dpkg_deb != None:
        result = ctx.execute([dpkg_deb, "-x", deb, "."])
        if result.return_code != 0:
            fail("third_party/bubblewrap: dpkg-deb -x %s failed: %s" % (label, result.stderr))
        return

    for tool in ["ar", "tar", "sh"]:
        if ctx.which(tool) == None:
            fail(
                "third_party/bubblewrap: extracting %s needs dpkg-deb or, " % label +
                "as a fallback, the host tools ar, tar, and sh; %r is missing" % tool,
            )
    result = ctx.execute([
        "sh",
        "-c",
        'set -e; member="$(ar t "$1" | grep "^data\\.tar")"; ar p "$1" "$member" | tar -x -C "$2"',
        "_",
        deb,
        ".",
    ])
    if result.return_code != 0:
        fail("third_party/bubblewrap: extracting %s failed: %s" % (label, result.stderr))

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
            "third_party/bubblewrap: strip_tool %r is not a file and has no alias declaration" %
            ctx.attr.strip_tool,
        )
    actual_marker = 'actual = "'
    actual_at = wrapper.find(actual_marker, name_at)
    if actual_at < 0:
        fail(
            "third_party/bubblewrap: strip_tool alias %r has no actual target" %
            ctx.attr.strip_tool,
        )
    actual_start = actual_at + len(actual_marker)
    actual_end = wrapper.find('"', actual_start)
    if actual_end < 0:
        fail(
            "third_party/bubblewrap: strip_tool alias %r has a malformed actual target" %
            ctx.attr.strip_tool,
        )
    resolved = ctx.path(Label(wrapper[actual_start:actual_end]))
    if not resolved.exists:
        fail(
            "third_party/bubblewrap: resolved strip_tool %r does not exist" %
            wrapper[actual_start:actual_end],
        )
    return resolved

def _bubblewrap_archive_impl(ctx):
    pin = _parse_pin(ctx)
    binary = pin["binary_path"]

    for entry in pin["files"]:
        ctx.download(
            url = entry["url"],
            sha256 = entry["sha256"],
            output = entry["dest"],
        )
        _extract_deb(ctx, entry["dest"], entry["package"])

    actual_sha256 = _sha256_of(ctx, binary)
    if actual_sha256 != pin["binary_sha256"]:
        fail(
            "third_party/bubblewrap: binary_sha256 mismatch for %r: expected %s, got %s" % (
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
            "third_party/bubblewrap: llvm-strip failed for %r: %s" % (
                binary,
                strip_result.stderr,
            ),
        )

    stripped_sha256 = _sha256_of(ctx, binary)
    if stripped_sha256 != pin["stripped_binary_sha256"]:
        fail(
            "third_party/bubblewrap: stripped_binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary,
                pin["stripped_binary_sha256"],
                stripped_sha256,
            ),
        )

    ctx.file("BUILD.bazel", _render_build_file())

_bubblewrap_archive = repository_rule(
    implementation = _bubblewrap_archive_impl,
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
    doc = "Downloads the pinned Debian packages, verifies and strips bwrap, and generates BUILD.bazel.",
)

def _bubblewrap_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _bubblewrap_archive(
                name = tag.name,
                pin = tag.pin,
            )

bubblewrap = module_extension(
    implementation = _bubblewrap_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
