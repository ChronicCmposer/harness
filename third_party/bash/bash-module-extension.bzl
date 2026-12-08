"""Module extension for the pinned GNU Bash source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only, strip_prefix, and the ordered list of upstream
patches. The extension downloads bash-5.3.tar.gz, strips its top-level
directory, downloads every patch in `patches` order, and applies each one with
`patch -p0` inside the extracted tree. Any failed patch aborts the fetch with
the patch asset name and its exit code.

Bash is configure-driven, but the configure/make outputs this build needs are
committed under //third_party/bash:overlay and installed into the external repo
by this extension. The extension therefore never runs configure or make at
build time. It renders a real cc_binary that compiles the pinned sources plus
the committed generated sources (config.h, syntax.c, y.tab.c, the generated
builtin .c files, and so on) against the repository's hermetic static-musl
LLVM toolchain. The result is a genuinely statically linked bash executable.

Consumers wire this into MODULE.bazel:

       bash = use_extension(
           "//third_party/bash:bash-module-extension.bzl",
           "bash",
       )
       bash.archive(name = "bash")
       use_repo(bash, "bash")

The generated external BUILD exposes a statically linked executable at
`@bash//:bash`.
"""

_PIN = Label("//third_party/bash:pin.json")
_OVERLAY = Label("//third_party/bash:overlay")
_OVERLAY_ROOT = "third_party/bash/overlay/"
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/bash/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/bash/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _upstream_basename(upstream):
    # Drop any query or fragment before taking the final path segment, matching
    # the verifier's upstreamBasename.
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _validate_patches(patches):
    if type(patches) != "list" or len(patches) == 0:
        fail("third_party/bash/pin.json: patches must be a non-empty list")
    for i in range(len(patches)):
        entry = patches[i]
        if type(entry) != "dict":
            fail("third_party/bash/pin.json: patch #%d must be an object" % (i + 1))
        for field in ["asset", "url", "sha256"]:
            _require(entry, field)
        asset = entry["asset"]
        if asset in ("", ".", "..") or "/" in asset or "\\" in asset:
            fail("third_party/bash/pin.json: patch #%d asset %r must be a bare filename" % (i + 1, asset))
        if not entry["url"].startswith("https://"):
            fail("third_party/bash/pin.json: patch %r url %r is not https" % (asset, entry["url"]))
        sha256 = entry["sha256"]
        if len(sha256) != 64 or not _is_lower_hex(sha256):
            fail("third_party/bash/pin.json: patch %r sha256 %r is not 64 lowercase hex digits" % (asset, sha256))

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset"]:
        _require(pin, field)

    source_only = pin.get("source_only", False)
    if type(source_only) != "bool":
        fail("third_party/bash/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/bash/pin.json: bash is a source-only dependency")
    if "binary" in pin:
        fail("third_party/bash/pin.json: source-only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/bash/pin.json: upstream %r is not https" % pin["upstream"])

    if len(pin["sha256"]) != 64 or not _is_lower_hex(pin["sha256"]):
        fail("third_party/bash/pin.json: sha256 %r is not 64 lowercase hex digits" % pin["sha256"])

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/bash/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    if "strip_prefix" not in pin:
        fail("third_party/bash/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/bash/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/bash/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/bash/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    _validate_patches(pin.get("patches"))

    return pin

def _render_build_file():
    # The configure/make outputs are installed by this extension, so this is a
    # plain cc_binary over the pinned plus committed generated sources.
    return '''load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

cc_library(
    name = "bash_readline",
    srcs = [
        "lib/readline/readline.c",
        "lib/readline/vi_mode.c",
        "lib/readline/funmap.c",
        "lib/readline/keymaps.c",
        "lib/readline/parens.c",
        "lib/readline/search.c",
        "lib/readline/rltty.c",
        "lib/readline/complete.c",
        "lib/readline/bind.c",
        "lib/readline/isearch.c",
        "lib/readline/display.c",
        "lib/readline/signals.c",
        "lib/readline/util.c",
        "lib/readline/kill.c",
        "lib/readline/undo.c",
        "lib/readline/macro.c",
        "lib/readline/input.c",
        "lib/readline/callback.c",
        "lib/readline/terminal.c",
        "lib/readline/text.c",
        "lib/readline/nls.c",
        "lib/readline/misc.c",
        "lib/readline/history.c",
        "lib/readline/histexpand.c",
        "lib/readline/histfile.c",
        "lib/readline/histsearch.c",
        "lib/readline/savestring.c",
        "lib/readline/mbutil.c",
        "lib/readline/colors.c",
        "lib/readline/parse-colors.c",
        "lib/readline/compat.c",
    ],
    textual_hdrs = ["lib/readline/emacs_keymap.c", "lib/readline/vi_keymap.c"],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h"],
    deps = [":bash_headers"],
)

cc_library(
    name = "bash_sh",
    srcs = [
        "lib/sh/clktck.c",
        "lib/sh/clock.c",
        "lib/sh/getenv.c",
        "lib/sh/oslib.c",
        "lib/sh/setlinebuf.c",
        "lib/sh/strnlen.c",
        "lib/sh/itos.c",
        "lib/sh/zread.c",
        "lib/sh/zwrite.c",
        "lib/sh/shtty.c",
        "lib/sh/shmatch.c",
        "lib/sh/eaccess.c",
        "lib/sh/netconn.c",
        "lib/sh/netopen.c",
        "lib/sh/timeval.c",
        "lib/sh/makepath.c",
        "lib/sh/pathcanon.c",
        "lib/sh/pathphys.c",
        "lib/sh/tmpfile.c",
        "lib/sh/stringlist.c",
        "lib/sh/stringvec.c",
        "lib/sh/spell.c",
        "lib/sh/shquote.c",
        "lib/sh/strtrans.c",
        "lib/sh/snprintf.c",
        "lib/sh/mailstat.c",
        "lib/sh/fmtulong.c",
        "lib/sh/fmtullong.c",
        "lib/sh/fmtumax.c",
        "lib/sh/zcatfd.c",
        "lib/sh/zmapfd.c",
        "lib/sh/winsize.c",
        "lib/sh/wcsdup.c",
        "lib/sh/fpurge.c",
        "lib/sh/zgetline.c",
        "lib/sh/mbscmp.c",
        "lib/sh/mbsncmp.c",
        "lib/sh/uconvert.c",
        "lib/sh/ufuncs.c",
        "lib/sh/casemod.c",
        "lib/sh/input_avail.c",
        "lib/sh/mbscasecmp.c",
        "lib/sh/fnxform.c",
        "lib/sh/unicode.c",
        "lib/sh/shmbchar.c",
        "lib/sh/strvis.c",
        "lib/sh/strscpy.c",
        "lib/sh/anonfile.c",
        "lib/sh/compat.c",
        "lib/sh/utf8.c",
        "lib/sh/random.c",
        "lib/sh/gettimeofday.c",
        "lib/sh/timers.c",
        "lib/sh/wcsnwidth.c",
        "lib/sh/mbschr.c",
    ],
    textual_hdrs = ["lib/sh/fmtulong.c"],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h"],
    deps = [":bash_headers"],
)

cc_library(
    name = "bash_glob",
    srcs = [
        "lib/glob/glob.c",
        "lib/glob/strmatch.c",
        "lib/glob/smatch.c",
        "lib/glob/xmbsrtowcs.c",
        "lib/glob/gmisc.c",
    ],
    textual_hdrs = ["lib/glob/glob_loop.c", "lib/glob/gm_loop.c", "lib/glob/sm_loop.c"],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h"],
    deps = [":bash_headers"],
)

cc_library(
    name = "bash_tilde",
    srcs = [
        "lib/tilde/tilde.c",
    ],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h"],
    deps = [":bash_headers"],
)

cc_library(
    name = "bash_termcap",
    srcs = [
        "lib/termcap/termcap.c",
        "lib/termcap/tparam.c",
    ],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h"],
    deps = [":bash_headers"],
)

cc_library(
    name = "bash_builtins",
    srcs = [
        "builtins/builtins.c",
        "builtins/alias.c",
        "builtins/bind.c",
        "builtins/break.c",
        "builtins/builtin.c",
        "builtins/caller.c",
        "builtins/cd.c",
        "builtins/colon.c",
        "builtins/command.c",
        "builtins/common.c",
        "builtins/declare.c",
        "builtins/echo.c",
        "builtins/enable.c",
        "builtins/eval.c",
        "builtins/evalfile.c",
        "builtins/evalstring.c",
        "builtins/exec.c",
        "builtins/exit.c",
        "builtins/fc.c",
        "builtins/fg_bg.c",
        "builtins/hash.c",
        "builtins/help.c",
        "builtins/history.c",
        "builtins/jobs.c",
        "builtins/kill.c",
        "builtins/let.c",
        "builtins/mapfile.c",
        "builtins/pushd.c",
        "builtins/read.c",
        "builtins/return.c",
        "builtins/set.c",
        "builtins/setattr.c",
        "builtins/shift.c",
        "builtins/source.c",
        "builtins/suspend.c",
        "builtins/test.c",
        "builtins/times.c",
        "builtins/trap.c",
        "builtins/type.c",
        "builtins/ulimit.c",
        "builtins/umask.c",
        "builtins/wait.c",
        "builtins/getopts.c",
        "builtins/shopt.c",
        "builtins/printf.c",
        "builtins/getopt.c",
        "builtins/bashgetopt.c",
        "builtins/complete.c",
    ],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h"],
    deps = [":bash_headers"],
)

cc_library(
    name = "bash_headers",
    hdrs = glob([
        "*.h",
        "include/*.h",
        "lib/**/*.h",
        "builtins/*.h",
    ]),
    includes = [".", "include", "lib", "lib/termcap"],
)

cc_binary(
    name = "bash",
    srcs = [
        "shell.c",
        "eval.c",
        "y.tab.c",
        "general.c",
        "make_cmd.c",
        "print_cmd.c",
        "dispose_cmd.c",
        "execute_cmd.c",
        "variables.c",
        "copy_cmd.c",
        "error.c",
        "expr.c",
        "flags.c",
        "jobs.c",
        "subst.c",
        "hashcmd.c",
        "hashlib.c",
        "mailcheck.c",
        "trap.c",
        "input.c",
        "unwind_prot.c",
        "pathexp.c",
        "sig.c",
        "test.c",
        "version.c",
        "alias.c",
        "array.c",
        "arrayfunc.c",
        "assoc.c",
        "braces.c",
        "bracecomp.c",
        "bashhist.c",
        "bashline.c",
        "list.c",
        "stringlib.c",
        "locale.c",
        "findcmd.c",
        "redir.c",
        "pcomplete.c",
        "pcomplib.c",
        "syntax.c",
        "xmalloc.c",
    ],
    includes = [".", "include", "lib", "lib/termcap"],
    copts = ["-DHAVE_CONFIG_H", "-DSHELL", "-include", "buildflags.h", "-O2"],
    linkopts = ["-static"],
    linkstatic = True,
    deps = [
        ":bash_headers",
        ":bash_readline",
        ":bash_sh",
        ":bash_glob",
        ":bash_tilde",
        ":bash_termcap",
        ":bash_builtins",
    ],
)
'''

def _bash_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )

    root = ctx.path(".")
    patches = pin["patches"]
    for i in range(len(patches)):
        asset = pin["patches"][i]["asset"]
        output = "_patches/" + asset
        ctx.download(
            url = pin["patches"][i]["url"],
            sha256 = pin["patches"][i]["sha256"],
            output = output,
        )
        result = ctx.execute(
            ["patch", "-p0", "--batch", "-i", output],
            working_directory = str(root),
        )
        if result.return_code != 0:
            fail(
                "third_party/bash: applying patch %s failed with exit %d\nstdout:\n%s\nstderr:\n%s" % (
                    asset,
                    result.return_code,
                    result.stdout,
                    result.stderr,
                ),
            )

    overlay_dir = ctx.path(ctx.attr.overlay)
    listing = ctx.execute(["find", str(overlay_dir), "-type", "f"])
    if listing.return_code != 0:
        fail("third_party/bash: listing overlay failed: %s" % listing.stderr)
    prefix = str(overlay_dir) + "/"
    for full_path in listing.stdout.split("\n"):
        if full_path == "":
            continue
        if not full_path.startswith(prefix):
            fail("third_party/bash: overlay file %s is not under %s" % (full_path, _OVERLAY_ROOT))
        relative = full_path[len(prefix):]
        ctx.file(relative, ctx.read(ctx.path(full_path)))

    ctx.file("BUILD.bazel", _render_build_file())

_bash_archive = repository_rule(
    implementation = _bash_archive_impl,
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
    doc = "Fetches bash-5.3, applies the pinned patches in order, installs the committed configure/make outputs, and generates BUILD.bazel.",
)

def _bash_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _bash_archive(
                name = tag.name,
                pin = tag.pin,
            )

bash = module_extension(
    implementation = _bash_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
