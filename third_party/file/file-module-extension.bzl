"""Module extension for the pinned file/libmagic source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, and strip_prefix. The extension downloads the
pinned file release tarball from astron.com, strips its top-level directory,
installs the committed overlay files (the configure-generated config.h and the
generated src/magic.h), and generates the external repo's BUILD.bazel from
code.

The generated BUILD compiles a static libmagic and a static `file` binary from
the pinned sources. The magic database is not shipped precompiled in the
tarball; a genrule runs the just-built `file` over the pinned magic/Magdir
sources to produce magic.mgc. The overlay src/magic_path.h defines MAGIC as
"/usr/share/misc/magic.mgc" and is force-included, matching the path
core/BUILD.bazel installs the database at.

Compression backends (zlib, bz2, xz, zstd, lzip) and libseccomp are disabled in
the committed config.h so the binary has no external shared dependencies.

Consumers wire this into MODULE.bazel:

       file = use_extension(
           "//third_party/file:file-module-extension.bzl",
           "file",
       )
       file.archive(name = "file")
       use_repo(file, "file")

Consumers then depend on //third_party/file:file and
//third_party/file:magic.mgc; @file// is the generated external repo.
"""

_PIN = Label("//third_party/file:pin.json")
_OVERLAY = Label("//third_party/file:overlay")
_HEX_DIGITS = "0123456789abcdef"



def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/file/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/file/pin.json: field %r must be a string" % field)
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
        fail("third_party/file/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/file/pin.json: file is a source-only pin")
    if "binary" in pin:
        fail("third_party/file/pin.json: source-only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/file/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/file/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/file/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/file/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/file/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/file/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/file/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/file/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file():
    return """load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

_MAGIC_COPTS = [
    "-DHAVE_CONFIG_H",
    "-D_GNU_SOURCE",
    "-include",
    "magic_path.h",
]

cc_library(
    name = "libmagic",
    srcs = ['src/buffer.c', 'src/magic.c', 'src/apprentice.c', 'src/softmagic.c', 'src/ascmagic.c', 'src/encoding.c', 'src/compress.c', 'src/is_csv.c', 'src/is_json.c', 'src/is_simh.c', 'src/is_tar.c', 'src/readelf.c', 'src/print.c', 'src/fsmagic.c', 'src/funcs.c', 'src/apptype.c', 'src/der.c', 'src/cdf.c', 'src/cdf_time.c', 'src/readcdf.c', 'src/fmtcheck.c', 'src/strlcpy.c', 'src/strlcat.c', 'src/swap.c'],
    hdrs = glob([
        "src/*.h",
    ]) + ["config.h"],
    includes = [
        ".",
        "src",
    ],
    linkstatic = True,
    copts = _MAGIC_COPTS,
)

cc_binary(
    name = "file",
    srcs = ['src/file.c', 'src/seccomp.c', 'src/landlock.c'],
    includes = [
        ".",
        "src",
    ],
    copts = _MAGIC_COPTS,
    linkopts = ["-static", "-lm", "-Wl,-s"],
    linkstatic = True,
    deps = [":libmagic"],
)

# Compile the pinned magic/Magdir sources with the just-built file binary.
# The binary is a dependency (not a tool) so it is built for the target musl
# configuration, which is statically linked and therefore also runs on the
# glibc execution host. Declaring it under `tools` would build it with the
# glibc exec toolchain, which cannot link a static binary here.
genrule(
    name = "magic_mgc",
    srcs = glob(["magic/Magdir/**"]) + [":file"],
    outs = ["magic.mgc"],
    cmd = "out=$$PWD/$@ && tool=$$PWD/$(location :file) && magicroot=$$(dirname $$(dirname $(location magic/Magdir/acorn))) && tmp=$$(dirname $$out)/magic-src && mkdir -p $$tmp && cp -R $$magicroot/Magdir $$tmp/Magdir && cd $$tmp && $$tool -C -m Magdir && cp Magdir.mgc $$out",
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
        fail("third_party/file overlay: directory nesting exceeds 32 levels")
    return files

def _install_overlay(ctx):
    root = ctx.path(ctx.attr.overlay)
    if not root.is_dir:
        fail("third_party/file overlay: %s is not a directory" % root)
    for file, relative in _overlay_files(root):
        ctx.file(relative, ctx.read(file))

def _file_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    _install_overlay(ctx)
    ctx.file("BUILD.bazel", _render_build_file())

_file_archive = repository_rule(
    implementation = _file_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "overlay": attr.label(
            default = _OVERLAY,
            allow_files = True,
        ),
    },
    doc = "Fetches the file source archive pinned in pin.json, installs the overlay, and generates BUILD.bazel.",
)

def _file_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _file_archive(
                name = tag.name,
                pin = tag.pin,
                overlay = tag.overlay,
            )

file = module_extension(
    implementation = _file_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
                "overlay": attr.label(
                    default = _OVERLAY,
                    allow_files = True,
                ),
            },
        ),
    },
)
