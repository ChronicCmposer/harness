"""Module extension for the pinned GNU grep source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, and strip_prefix. The extension downloads the
pinned GNU grep release tarball, strips its top-level directory, installs the
committed configure/make outputs under overlay/, and generates the external
repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

    grep = use_extension("//third_party/grep:grep-module-extension.bzl", "grep")
    grep.archive(name = "grep")
    use_repo(grep, "grep")

Consumers then depend on //third_party/grep:grep (or :egrep/:fgrep);
@grep//:grep is the generated static executable.
"""

_PIN = Label("//third_party/grep:pin.json")
_OVERLAY = Label("//third_party/grep:overlay")
_HEX_DIGITS = "0123456789abcdef"


def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/grep/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/grep/pin.json: field %r must be a string" % field)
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
        fail("third_party/grep/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/grep/pin.json: grep is a source-only pin")
    if "binary" in pin:
        fail("third_party/grep/pin.json: source_only pins must not set 'binary'")
    if not pin["upstream"].startswith("https://"):
        fail("third_party/grep/pin.json: upstream %r is not https" % pin["upstream"])
    sha256 = pin["sha256"]
    if len(sha256) != 64 or not _is_lower_hex(sha256):
        fail("third_party/grep/pin.json: sha256 %r is not 64 lowercase hex digits" % sha256)
    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/grep/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))
    if "strip_prefix" not in pin:
        fail("third_party/grep/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/grep/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/grep/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/grep/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)
    return pin

def _render_build_file():
    return """load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

exports_files(["egrep", "fgrep"])

cc_library(
    name = "grepheaders",
    hdrs = glob(["src/*.h"]),
    includes = ["src"],
)

cc_library(
    name = "greputils",
    srcs = ['lib/argmatch.c', 'lib/basename-lgpl.c', 'lib/binary-io.c', 'lib/bitrotate.c', 'lib/btoc32.c', 'lib/c-ctype.c', 'lib/c-stack.c', 'lib/c-strcasecmp.c', 'lib/c32_apply_type_test.c', 'lib/c32_get_type_test.c', 'lib/c32isalnum.c', 'lib/c32isalpha.c', 'lib/c32isblank.c', 'lib/c32iscntrl.c', 'lib/c32isdigit.c', 'lib/c32isgraph.c', 'lib/c32islower.c', 'lib/c32isprint.c', 'lib/c32ispunct.c', 'lib/c32isspace.c', 'lib/c32isupper.c', 'lib/c32isxdigit.c', 'lib/c32tob.c', 'lib/c32tolower.c', 'lib/c32toupper.c', 'lib/chdir-long.c', 'lib/cloexec.c', 'lib/close-stream.c', 'lib/closeout.c', 'lib/colorize.c', 'lib/creat-safer.c', 'lib/cycle-check.c', 'lib/dfa.c', 'lib/dirname-lgpl.c', 'lib/dup-safer.c', 'lib/error.c', 'lib/exclude.c', 'lib/exitfail.c', 'lib/fcntl.c', 'lib/fd-hook.c', 'lib/fd-safer.c', 'lib/filenamecat-lgpl.c', 'lib/free.c', 'lib/fts.c', 'lib/getopt.c', 'lib/getopt1.c', 'lib/getprogname.c', 'lib/glthread/lock.c', 'lib/glthread/once.c', 'lib/glthread/threadlib.c', 'lib/hard-locale.c', 'lib/hash.c', 'lib/i-ring.c', 'lib/ialloc.c', 'lib/localcharset.c', 'lib/localeinfo.c', 'lib/malloc/dynarray_at_failure.c', 'lib/malloc/dynarray_emplace_enlarge.c', 'lib/malloc/dynarray_finalize.c', 'lib/malloc/dynarray_resize.c', 'lib/malloc/dynarray_resize_clear.c', 'lib/malloca.c', 'lib/mbscasecmp.c', 'lib/mbsrtoc32s-state.c', 'lib/mbsrtoc32s.c', 'lib/mbszero.c', 'lib/mcel.c', 'lib/memchr2.c', 'lib/nl_langinfo.c', 'lib/obstack.c', 'lib/open-safer.c', 'lib/openat-die.c', 'lib/openat-proc.c', 'lib/openat-safer.c', 'lib/opendirat.c', 'lib/pipe-safer.c', 'lib/quotearg.c', 'lib/rawmemchr.c', 'lib/regex.c', 'lib/safe-read.c', 'lib/same-inode.c', 'lib/save-cwd.c', 'lib/setlocale-lock.c', 'lib/setlocale_null-unlocked.c', 'lib/setlocale_null.c', 'lib/sigsegv.c', 'lib/stackvma.c', 'lib/stat-time.c', 'lib/stdlib.c', 'lib/str_endswith.c', 'lib/stripslash.c', 'lib/strnlen1.c', 'lib/strtoll.c', 'lib/unicase/tolower.c', 'lib/unicase/toupper.c', 'lib/unictype/ctype_alnum.c', 'lib/unictype/ctype_alpha.c', 'lib/unictype/ctype_blank.c', 'lib/unictype/ctype_cntrl.c', 'lib/unictype/ctype_digit.c', 'lib/unictype/ctype_graph.c', 'lib/unictype/ctype_lower.c', 'lib/unictype/ctype_print.c', 'lib/unictype/ctype_punct.c', 'lib/unictype/ctype_space.c', 'lib/unictype/ctype_upper.c', 'lib/unictype/ctype_xdigit.c', 'lib/unistd.c', 'lib/unistr/u32-chr.c', 'lib/unistr/u32-cpy.c', 'lib/unistr/u32-pcpy.c', 'lib/unistr/u32-strcat.c', 'lib/unistr/u32-strlen.c', 'lib/version-etc-fsf.c', 'lib/version-etc.c', 'lib/wctype-h.c', 'lib/wmempcpy.c', 'lib/xalloc-die.c', 'lib/xbinary-io.c', 'lib/xmalloc.c', 'lib/xstrtoimax.c', 'lib/xstrtol.c', 'lib/xstrtoul.c'],
    hdrs = glob(["lib/**/*.h"]) + ["config.h"],
    textual_hdrs = glob(["lib/**/*.c"]),
    includes = [".", "lib"],
    copts = ["-DHAVE_CONFIG_H"],
    linkstatic = True,
)

cc_binary(
    name = "grep",
    srcs = [
        "src/dfasearch.c",
        "src/grep.c",
        "src/kwsearch.c",
        "src/kwset.c",
        "src/pcresearch.c",
        "src/searchutils.c",
    ],
    includes = [".", "lib", "src"],
    copts = ["-DHAVE_CONFIG_H"],
    linkopts = ["-static", "-Wl,-s"],
    linkstatic = True,
    deps = [
        ":grepheaders",
        ":greputils",
        "@pcre2//:pcre2",
    ],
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
        fail("third_party/grep overlay: directory nesting exceeds 32 levels")
    return files

def _install_overlay(ctx):
    root = ctx.path(ctx.attr.overlay)
    if not root.is_dir:
        fail("third_party/grep overlay: %s is not a directory" % root)
    for file, relative in _overlay_files(root):
        ctx.file(relative, ctx.read(file))

def _grep_archive_impl(ctx):
    pin = _parse_pin(ctx)
    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    _install_overlay(ctx)
    ctx.file("BUILD.bazel", _render_build_file())

_grep_archive = repository_rule(
    implementation = _grep_archive_impl,
    attrs = {
        "pin": attr.label(default = _PIN, allow_single_file = True),
        "overlay": attr.label(default = _OVERLAY, allow_files = True),
    },
    doc = "Fetches the GNU grep source archive pinned in pin.json, installs the overlay, and generates BUILD.bazel.",
)

def _grep_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _grep_archive(
                name = tag.name,
                pin = tag.pin,
                overlay = tag.overlay,
            )

grep = module_extension(
    implementation = _grep_impl,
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
