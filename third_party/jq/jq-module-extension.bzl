"""Module extension for the pinned jq source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, and strip_prefix. The extension downloads the
pinned jq release tarball from GitHub, strips its top-level directory, installs
the committed overlay files, and generates the external repo's BUILD.bazel from
code.

The jq release tarball already contains the generated src/parser.c and
src/lexer.c plus the bundled vendor/oniguruma and vendor/decNumber sources, so
no bison or flex is needed. The generated BUILD compiles jq and its bundled oniguruma into a fully
static `jq` binary; no configure, make, or prebuilt archive is used.

The overlay holds the files a build would otherwise generate:

  * src/builtin.inc    - sed-expanded src/builtin.jq (from `make`)
  * src/config_opts.inc - the configure argument string (from `make`)
  * vendor/oniguruma/src/config.h - oniguruma's configure-generated config.h

They were produced once for this exact pin outside the repo and are committed
under third_party/jq/overlay/. jq itself has no configure-generated config.h
(upstream passes its feature macros on the command line via DEFS), so the
generated BUILD supplies the musl-compatible equivalents as copts.

Consumers wire this into MODULE.bazel:

       jq = use_extension(
           "//third_party/jq:jq-module-extension.bzl",
           "jq",
       )
       jq.archive(name = "jq")
       use_repo(jq, "jq")

Consumers then depend on //third_party/jq:jq; @jq//:jq is the generated
external target.
"""

_PIN = Label("//third_party/jq:pin.json")
_OVERLAY = Label("//third_party/jq:overlay")
_HEX_DIGITS = "0123456789abcdef"




def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/jq/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/jq/pin.json: field %r must be a string" % field)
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
        fail("third_party/jq/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/jq/pin.json: jq is a source-only pin")
    if "binary" in pin:
        fail("third_party/jq/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/jq/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/jq/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/jq/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/jq/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/jq/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/jq/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/jq/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/jq/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file():
    return """load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

# Bundled oniguruma, matching upstream's `--with-oniguruma=builtin` build.
# Its configure-generated config.h is installed by the repository rule.
cc_library(
    name = "oniguruma",
    srcs = ['vendor/oniguruma/src/regparse.c', 'vendor/oniguruma/src/regcomp.c', 'vendor/oniguruma/src/regexec.c', 'vendor/oniguruma/src/regenc.c', 'vendor/oniguruma/src/regerror.c', 'vendor/oniguruma/src/regext.c', 'vendor/oniguruma/src/regsyntax.c', 'vendor/oniguruma/src/regtrav.c', 'vendor/oniguruma/src/regversion.c', 'vendor/oniguruma/src/st.c', 'vendor/oniguruma/src/reggnu.c', 'vendor/oniguruma/src/unicode.c', 'vendor/oniguruma/src/unicode_unfold_key.c', 'vendor/oniguruma/src/unicode_fold1_key.c', 'vendor/oniguruma/src/unicode_fold2_key.c', 'vendor/oniguruma/src/unicode_fold3_key.c', 'vendor/oniguruma/src/ascii.c', 'vendor/oniguruma/src/utf8.c', 'vendor/oniguruma/src/utf16_be.c', 'vendor/oniguruma/src/utf16_le.c', 'vendor/oniguruma/src/utf32_be.c', 'vendor/oniguruma/src/utf32_le.c', 'vendor/oniguruma/src/euc_jp.c', 'vendor/oniguruma/src/euc_jp_prop.c', 'vendor/oniguruma/src/sjis.c', 'vendor/oniguruma/src/sjis_prop.c', 'vendor/oniguruma/src/iso8859_1.c', 'vendor/oniguruma/src/iso8859_2.c', 'vendor/oniguruma/src/iso8859_3.c', 'vendor/oniguruma/src/iso8859_4.c', 'vendor/oniguruma/src/iso8859_5.c', 'vendor/oniguruma/src/iso8859_6.c', 'vendor/oniguruma/src/iso8859_7.c', 'vendor/oniguruma/src/iso8859_8.c', 'vendor/oniguruma/src/iso8859_9.c', 'vendor/oniguruma/src/iso8859_10.c', 'vendor/oniguruma/src/iso8859_11.c', 'vendor/oniguruma/src/iso8859_13.c', 'vendor/oniguruma/src/iso8859_14.c', 'vendor/oniguruma/src/iso8859_15.c', 'vendor/oniguruma/src/iso8859_16.c', 'vendor/oniguruma/src/euc_tw.c', 'vendor/oniguruma/src/euc_kr.c', 'vendor/oniguruma/src/big5.c', 'vendor/oniguruma/src/gb18030.c', 'vendor/oniguruma/src/koi8_r.c', 'vendor/oniguruma/src/cp1251.c', 'vendor/oniguruma/src/onig_init.c'],
    hdrs = [
        "vendor/oniguruma/src/config.h",
        "vendor/oniguruma/src/oniguruma.h",
        "vendor/oniguruma/src/oniggnu.h",
        "vendor/oniguruma/src/regint.h",
        "vendor/oniguruma/src/regparse.h",
        "vendor/oniguruma/src/regenc.h",
        "vendor/oniguruma/src/st.h",
    ],
    # unicode.c #includes these generated tables rather than compiling them.
    textual_hdrs = [
        "vendor/oniguruma/src/unicode_egcb_data.c",
        "vendor/oniguruma/src/unicode_fold_data.c",
        "vendor/oniguruma/src/unicode_property_data.c",
        "vendor/oniguruma/src/unicode_property_data_posix.c",
        "vendor/oniguruma/src/unicode_wb_data.c",
    ],
    includes = ["vendor/oniguruma/src"],
    linkstatic = True,
    copts = ["-D_GNU_SOURCE"],
)

cc_library(
    name = "libjq",
    srcs = ['src/builtin.c', 'src/bytecode.c', 'src/compile.c', 'src/execute.c', 'src/jq_test.c', 'src/jv.c', 'src/jv_alloc.c', 'src/jv_aux.c', 'src/jv_dtoa.c', 'src/jv_file.c', 'src/jv_parse.c', 'src/jv_print.c', 'src/jv_unicode.c', 'src/linker.c', 'src/locfile.c', 'src/util.c', 'vendor/decNumber/decContext.c', 'vendor/decNumber/decNumber.c', 'src/jv_dtoa_tsd.c', 'src/lexer.c', 'src/parser.c'],
    hdrs = glob([
        "src/*.h",
        "vendor/decNumber/*.h",
    ]) + [
        "src/builtin.inc",
        "src/config_opts.inc",
    ],
    includes = [
        ".",
        "src",
        "vendor",
    ],
    linkstatic = True,
    copts = ['-D_GNU_SOURCE', '-DHAVE_MEMMEM=1', '-DUSE_DECNUM=1', '-DHAVE_PTHREAD=1', '-DHAVE_ALLOCA_H=1', '-DHAVE_ALLOCA=1', '-DHAVE_ISATTY=1', '-DHAVE_STRPTIME=1', '-DHAVE_STRFTIME=1', '-DHAVE_SETENV=1', '-DHAVE_TIMEGM=1', '-DHAVE_GMTIME_R=1', '-DHAVE_GMTIME=1', '-DHAVE_LOCALTIME_R=1', '-DHAVE_LOCALTIME=1', '-DHAVE_GETTIMEOFDAY=1', '-DHAVE_TM_TM_GMT_OFF=1', '-DHAVE_SETLOCALE=1', '-DHAVE_PTHREAD_KEY_CREATE=1', '-DHAVE_PTHREAD_ONCE=1', '-DHAVE_ATEXIT=1', '-DHAVE___THREAD=1', '-DIEEE_8087=1', '-DHAVE_LIBONIG=1', '-DHAVE_ACOS=1', '-DHAVE_ACOSH=1', '-DHAVE_ASIN=1', '-DHAVE_ASINH=1', '-DHAVE_ATAN=1', '-DHAVE_ATAN2=1', '-DHAVE_ATANH=1', '-DHAVE_CBRT=1', '-DHAVE_CEIL=1', '-DHAVE_COPYSIGN=1', '-DHAVE_COS=1', '-DHAVE_COSH=1', '-DHAVE_ERF=1', '-DHAVE_ERFC=1', '-DHAVE_EXP=1', '-DHAVE_EXP2=1', '-DHAVE_EXPM1=1', '-DHAVE_FABS=1', '-DHAVE_FDIM=1', '-DHAVE_FLOOR=1', '-DHAVE_FMA=1', '-DHAVE_FMAX=1', '-DHAVE_FMIN=1', '-DHAVE_FMOD=1', '-DHAVE_FREXP=1', '-DHAVE_HYPOT=1', '-DHAVE_ILOGB=1', '-DHAVE_J0=1', '-DHAVE_J1=1', '-DHAVE_JN=1', '-DHAVE_LDEXP=1', '-DHAVE_LGAMMA=1', '-DHAVE_LGAMMA_R=1', '-DHAVE_LOG=1', '-DHAVE_LOG10=1', '-DHAVE_LOG1P=1', '-DHAVE_LOG2=1', '-DHAVE_LOGB=1', '-DHAVE_MODF=1', '-DHAVE_NEARBYINT=1', '-DHAVE_NEXTAFTER=1', '-DHAVE_NEXTTOWARD=1', '-DHAVE_POW=1', '-DHAVE_REMAINDER=1', '-DHAVE_RINT=1', '-DHAVE_ROUND=1', '-DHAVE_SCALBLN=1', '-DHAVE_SCALBN=1', '-DHAVE_SIN=1', '-DHAVE_SINH=1', '-DHAVE_SQRT=1', '-DHAVE_TAN=1', '-DHAVE_TANH=1', '-DHAVE_TGAMMA=1', '-DHAVE_TRUNC=1', '-DHAVE_Y0=1', '-DHAVE_Y1=1', '-DHAVE_YN=1'],
    deps = [":oniguruma"],
)

cc_binary(
    name = "jq",
    srcs = ["src/main.c"],
    includes = [
        ".",
        "src",
    ],
    copts = ['-D_GNU_SOURCE', '-DHAVE_MEMMEM=1', '-DUSE_DECNUM=1', '-DHAVE_PTHREAD=1', '-DHAVE_ALLOCA_H=1', '-DHAVE_ALLOCA=1', '-DHAVE_ISATTY=1', '-DHAVE_STRPTIME=1', '-DHAVE_STRFTIME=1', '-DHAVE_SETENV=1', '-DHAVE_TIMEGM=1', '-DHAVE_GMTIME_R=1', '-DHAVE_GMTIME=1', '-DHAVE_LOCALTIME_R=1', '-DHAVE_LOCALTIME=1', '-DHAVE_GETTIMEOFDAY=1', '-DHAVE_TM_TM_GMT_OFF=1', '-DHAVE_SETLOCALE=1', '-DHAVE_PTHREAD_KEY_CREATE=1', '-DHAVE_PTHREAD_ONCE=1', '-DHAVE_ATEXIT=1', '-DHAVE___THREAD=1', '-DIEEE_8087=1', '-DHAVE_LIBONIG=1', '-DHAVE_ACOS=1', '-DHAVE_ACOSH=1', '-DHAVE_ASIN=1', '-DHAVE_ASINH=1', '-DHAVE_ATAN=1', '-DHAVE_ATAN2=1', '-DHAVE_ATANH=1', '-DHAVE_CBRT=1', '-DHAVE_CEIL=1', '-DHAVE_COPYSIGN=1', '-DHAVE_COS=1', '-DHAVE_COSH=1', '-DHAVE_ERF=1', '-DHAVE_ERFC=1', '-DHAVE_EXP=1', '-DHAVE_EXP2=1', '-DHAVE_EXPM1=1', '-DHAVE_FABS=1', '-DHAVE_FDIM=1', '-DHAVE_FLOOR=1', '-DHAVE_FMA=1', '-DHAVE_FMAX=1', '-DHAVE_FMIN=1', '-DHAVE_FMOD=1', '-DHAVE_FREXP=1', '-DHAVE_HYPOT=1', '-DHAVE_ILOGB=1', '-DHAVE_J0=1', '-DHAVE_J1=1', '-DHAVE_JN=1', '-DHAVE_LDEXP=1', '-DHAVE_LGAMMA=1', '-DHAVE_LGAMMA_R=1', '-DHAVE_LOG=1', '-DHAVE_LOG10=1', '-DHAVE_LOG1P=1', '-DHAVE_LOG2=1', '-DHAVE_LOGB=1', '-DHAVE_MODF=1', '-DHAVE_NEARBYINT=1', '-DHAVE_NEXTAFTER=1', '-DHAVE_NEXTTOWARD=1', '-DHAVE_POW=1', '-DHAVE_REMAINDER=1', '-DHAVE_RINT=1', '-DHAVE_ROUND=1', '-DHAVE_SCALBLN=1', '-DHAVE_SCALBN=1', '-DHAVE_SIN=1', '-DHAVE_SINH=1', '-DHAVE_SQRT=1', '-DHAVE_TAN=1', '-DHAVE_TANH=1', '-DHAVE_TGAMMA=1', '-DHAVE_TRUNC=1', '-DHAVE_Y0=1', '-DHAVE_Y1=1', '-DHAVE_YN=1'],
    linkopts = ["-static", "-lm", "-Wl,-s"],
    linkstatic = True,
    deps = [":libjq"],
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
        fail("third_party/jq overlay: directory nesting exceeds 32 levels")
    return files

def _install_overlay(ctx):
    root = ctx.path(ctx.attr.overlay)
    if not root.is_dir:
        fail("third_party/jq overlay: %s is not a directory" % root)
    for file, relative in _overlay_files(root):
        ctx.file(relative, ctx.read(file))

def _jq_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    _install_overlay(ctx)
    ctx.file("BUILD.bazel", _render_build_file())

_jq_archive = repository_rule(
    implementation = _jq_archive_impl,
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
    doc = "Fetches the jq source archive pinned in pin.json, installs the overlay, and generates BUILD.bazel.",
)

def _jq_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _jq_archive(
                name = tag.name,
                pin = tag.pin,
                overlay = tag.overlay,
            )

jq = module_extension(
    implementation = _jq_impl,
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
