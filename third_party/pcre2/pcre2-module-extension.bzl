"""Module extension for the pinned PCRE2 source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, and strip_prefix. The extension downloads the
pinned PCRE2 release tarball, strips its top-level directory, installs the
committed configure outputs under overlay/, and generates the external repo's
BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

    pcre2 = use_extension(
        "//third_party/pcre2:pcre2-module-extension.bzl",
        "pcre2",
    )
    pcre2.archive(name = "pcre2")
    use_repo(pcre2, "pcre2")

Consumers then depend on //third_party/pcre2:pcre2; @pcre2//:pcre2 is the
generated external target.
"""

_PIN = Label("//third_party/pcre2:pin.json")
_OVERLAY = Label("//third_party/pcre2:overlay")
_HEX_DIGITS = "0123456789abcdef"


def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/pcre2/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/pcre2/pin.json: field %r must be a string" % field)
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
        fail("third_party/pcre2/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/pcre2/pin.json: pcre2 is a source-only pin")
    if "binary" in pin:
        fail("third_party/pcre2/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/pcre2/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64 or not _is_lower_hex(sha256):
        fail("third_party/pcre2/pin.json: sha256 %r is not 64 lowercase hex digits" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/pcre2/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/pcre2/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/pcre2/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/pcre2/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/pcre2/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)
    return pin

def _render_build_file():
    return """load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

cc_library(
    name = "pcre2",
    srcs = ['src/pcre2_auto_possess.c', 'src/pcre2_chkdint.c', 'src/pcre2_compile.c', 'src/pcre2_compile_cgroup.c', 'src/pcre2_compile_class.c', 'src/pcre2_config.c', 'src/pcre2_context.c', 'src/pcre2_convert.c', 'src/pcre2_dfa_match.c', 'src/pcre2_error.c', 'src/pcre2_extuni.c', 'src/pcre2_find_bracket.c', 'src/pcre2_jit_compile.c', 'src/pcre2_maketables.c', 'src/pcre2_match.c', 'src/pcre2_match_data.c', 'src/pcre2_match_next.c', 'src/pcre2_newline.c', 'src/pcre2_ord2utf.c', 'src/pcre2_pattern_info.c', 'src/pcre2_script_run.c', 'src/pcre2_serialize.c', 'src/pcre2_string_utils.c', 'src/pcre2_study.c', 'src/pcre2_substitute.c', 'src/pcre2_substring.c', 'src/pcre2_tables.c', 'src/pcre2_ucd.c', 'src/pcre2_valid_utf.c', 'src/pcre2_xclass.c', 'src/pcre2_chartables.c'],
    hdrs = glob([
        "src/*.h",
        "deps/sljit/sljit_src/*.h",
    ]),
    textual_hdrs = glob([
        "deps/sljit/sljit_src/*.c",
        "deps/sljit/sljit_src/allocator_src/*.c",
    ]),
    includes = ["src"],
    copts = [
        "-DHAVE_CONFIG_H",
        "-DPCRE2_CODE_UNIT_WIDTH=8",
    ],
    linkstatic = True,
)
"""

def _overlay_files(root):
    files = []
    pending = [("", root)]
    for _ in range(32):
        if not pending:
            break
        next_pending = []
        for prefix, directory in pending:
            for child in directory.readdir():
                name = child.basename
                relative = name if prefix == "" else prefix + "/" + name
                if child.is_dir:
                    next_pending.append((relative, child))
                else:
                    files.append((child, relative))
        pending = next_pending
    if pending:
        fail("third_party/pcre2 overlay: directory nesting exceeds 32 levels")
    return files

def _install_overlay(ctx):
    root = ctx.path(ctx.attr.overlay)
    if not root.is_dir:
        fail("third_party/pcre2 overlay: %s is not a directory" % root)
    for file, relative in _overlay_files(root):
        ctx.file(relative, ctx.read(file))

def _pcre2_archive_impl(ctx):
    pin = _parse_pin(ctx)
    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    _install_overlay(ctx)
    ctx.file("BUILD.bazel", _render_build_file())

_pcre2_archive = repository_rule(
    implementation = _pcre2_archive_impl,
    attrs = {
        "pin": attr.label(default = _PIN, allow_single_file = True),
        "overlay": attr.label(default = _OVERLAY, allow_files = True),
    },
    doc = "Fetches the PCRE2 source archive pinned in pin.json, installs the overlay, and generates BUILD.bazel.",
)

def _pcre2_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _pcre2_archive(
                name = tag.name,
                pin = tag.pin,
                overlay = tag.overlay,
            )

pcre2 = module_extension(
    implementation = _pcre2_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
                "overlay": attr.label(default = _OVERLAY, allow_files = True),
            },
        ),
    },
)
