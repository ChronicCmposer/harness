"""Module extension for the pinned LLVM/Clang source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, strip_prefix, and owner_repo. The extension
downloads the pinned llvm-project source tarball, strips upstream Bazel BUILD
files, installs the committed minimal Bazel overlay, and generates the helper
and configuration headers the minimal build expects.
"""

_PIN = Label("//third_party/llvm-clang:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_MAX_DIRECTORIES = 100000
_LLVM_TARGETS = ["AArch64"]
_SOURCE_OVERLAY = "utils/bazel/llvm-project-overlay"
_STATIC_CONFIG_HEADERS = [
    "clang/include/clang/Config/config.h",
    "llvm/include/llvm/Config/Targets.h",
    "llvm/include/llvm/Config/config.h",
    "llvm/include/llvm/Config/llvm-config.h",
]
_TARGET_DEFS = [
    ("Targets", "TARGET", "@LLVM_ENUM_TARGETS@", _LLVM_TARGETS),
    ("AsmPrinters", "ASM_PRINTER", "@LLVM_ENUM_ASM_PRINTERS@", _LLVM_TARGETS),
    ("AsmParsers", "ASM_PARSER", "@LLVM_ENUM_ASM_PARSERS@", _LLVM_TARGETS),
    ("Disassemblers", "DISASSEMBLER", "@LLVM_ENUM_DISASSEMBLERS@", _LLVM_TARGETS),
    ("TargetMCAs", "TARGETMCA", "@LLVM_ENUM_TARGETMCAS@", []),
    ("TargetExegesis", "EXEGESIS", "@LLVM_ENUM_EXEGESIS@", _LLVM_TARGETS),
]
_OVERLAY_ENTRIES = [
    ("clang/include_overlay/clang/Basic/Builtins.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/Builtins.inc")),
    ("clang/include_overlay/clang/Basic/BuiltinTemplates.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/BuiltinTemplates.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticCommonCompatIDs.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticCommonCompatIDs.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticCommonEnums.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticCommonEnums.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticCommonInterface.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticCommonInterface.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticCommonKinds.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticCommonKinds.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticGroups.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticGroups.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticLexCompatIDs.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticLexCompatIDs.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticLexEnums.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticLexEnums.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticLexInterface.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticLexInterface.inc")),
    ("clang/include_overlay/clang/Basic/DiagnosticLexKinds.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/DiagnosticLexKinds.inc")),
    ("clang/include_overlay/clang/Basic/RegularKeywordAttrInfo.inc", Label("//third_party/llvm-clang:overlay/clang/include_overlay/clang/Basic/RegularKeywordAttrInfo.inc")),
]
_VERSION_KEYS = [
    "CMAKE_CXX_STANDARD",
    "LLVM_VERSION_MAJOR",
    "LLVM_VERSION_MINOR",
    "LLVM_VERSION_PATCH",
    "LLVM_VERSION_SUFFIX",
    "LLVM_VERSION",
    "PACKAGE_VERSION",
]


def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/llvm-clang/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/llvm-clang/pin.json: field %r must be a string" % field)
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
        fail("third_party/llvm-clang/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/llvm-clang/pin.json: llvm-clang is a source-only pin")
    if "binary" in pin:
        fail("third_party/llvm-clang/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/llvm-clang/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/llvm-clang/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/llvm-clang/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/llvm-clang/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/llvm-clang/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/llvm-clang/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/llvm-clang/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/llvm-clang/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin


def _extract_cmake_settings(content, settings):
    result = dict(settings)
    for line in content.splitlines():
        set_call = line.partition("(")
        if set_call[1] != "(" or set_call[0].strip().lower() != "set":
            continue
        key_value = set_call[2].strip()
        separator = key_value.find(" ")
        if separator < 0:
            continue
        key = key_value[:separator]
        if key == "LLVM_REQUIRED_CXX_STANDARD":
            key = "CMAKE_CXX_STANDARD"
        if key not in result or result[key] != None:
            continue
        result[key] = key_value[separator:].strip().partition(")")[0].partition(" ")[0]
    return result


def _llvm_settings(ctx):
    settings = {}
    for key in _VERSION_KEYS:
        settings[key] = None
    settings = _extract_cmake_settings(ctx.read("llvm/CMakeLists.txt"), settings)
    settings = _extract_cmake_settings(ctx.read("cmake/Modules/LLVMVersion.cmake"), settings)
    if settings["LLVM_VERSION_SUFFIX"] == None:
        settings["LLVM_VERSION_SUFFIX"] = ""
    for key in ["CMAKE_CXX_STANDARD", "LLVM_VERSION_MAJOR", "LLVM_VERSION_MINOR", "LLVM_VERSION_PATCH"]:
        if settings[key] == None:
            fail("third_party/llvm-clang: cannot determine %s from LLVM CMake files" % key)
    settings["LLVM_VERSION"] = "%s.%s.%s" % (
        settings["LLVM_VERSION_MAJOR"],
        settings["LLVM_VERSION_MINOR"],
        settings["LLVM_VERSION_PATCH"],
    )
    settings["PACKAGE_VERSION"] = settings["LLVM_VERSION"] + settings["LLVM_VERSION_SUFFIX"]
    return settings


def _render_build_file(major, minor, patch, version):
    return """load("@rules_cc//cc:defs.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

exports_files([
    "vars.bzl",
    "workspace_root.bzl",
])

cc_library(
    name = "llvm_config",
    hdrs = [
        "llvm/include/llvm/Config/Targets.h",
        "llvm/include/llvm/Config/abi-breaking.h",
        "llvm/include/llvm/Config/llvm-config.h",
    ],
    defines = [
        "LLVM_ON_UNIX=1",
        'LTDL_SHLIB_EXT=".so"',
        'LLVM_PLUGIN_EXT=".so"',
        "LLVM_ENABLE_LLVM_EXPORT_ANNOTATIONS=1",
        "LLVM_ENABLE_PLUGINS=1",
        "LLVM_ENABLE_THREADS=1",
        "HAVE_DEREGISTER_FRAME=1",
        "HAVE_LIBPTHREAD=1",
        "HAVE_PTHREAD_GETNAME_NP=1",
        "HAVE_PTHREAD_H=1",
        "HAVE_PTHREAD_SETNAME_NP=1",
        "HAVE_REGISTER_FRAME=1",
        "HAVE_SETENV_R=1",
        "HAVE_STRERROR_R=1",
        "HAVE_SYSEXITS_H=1",
        "HAVE_SYS_IOCTL_H=1",
        "HAVE_UNISTD_H=1",
        "_GNU_SOURCE",
        "HAVE_GETAUXVAL=1",
        "HAVE_SBRK=1",
        "HAVE_STRUCT_STAT_ST_MTIM_TV_NSEC=1",
        "HAVE_BUILTIN_THREAD_POINTER",
        'LLVM_NATIVE_ARCH="AArch64"',
        "LLVM_NATIVE_ASMPARSER=LLVMInitializeAArch64AsmParser",
        "LLVM_NATIVE_ASMPRINTER=LLVMInitializeAArch64AsmPrinter",
        "LLVM_NATIVE_DISASSEMBLER=LLVMInitializeAArch64Disassembler",
        "LLVM_NATIVE_TARGET=LLVMInitializeAArch64Target",
        "LLVM_NATIVE_TARGETINFO=LLVMInitializeAArch64TargetInfo",
        "LLVM_NATIVE_TARGETMC=LLVMInitializeAArch64TargetMC",
        "LLVM_NATIVE_TARGETMCA=LLVMInitializeAArch64TargetMCA",
        'LLVM_HOST_TRIPLE="aarch64-unknown-linux-gnu"',
        'LLVM_DEFAULT_TARGET_TRIPLE="aarch64-unknown-linux-gnu"',
        "LLVM_VERSION_MAJOR=%s",
        "LLVM_VERSION_MINOR=%s",
        "LLVM_VERSION_PATCH=%s",
        'LLVM_VERSION_STRING="%s"',
        "__STDC_LIMIT_MACROS",
        "__STDC_CONSTANT_MACROS",
        "__STDC_FORMAT_MACROS",
        "LLVM_HAS_AArch64_TARGET=1",
    ],
    includes = ["llvm/include"],
    textual_hdrs = [
        "llvm/include/llvm/Config/AsmParsers.def",
        "llvm/include/llvm/Config/AsmPrinters.def",
        "llvm/include/llvm/Config/Disassemblers.def",
        "llvm/include/llvm/Config/TargetExegesis.def",
        "llvm/include/llvm/Config/TargetMCAs.def",
        "llvm/include/llvm/Config/Targets.def",
        "llvm/include/llvm/Config/config.h",
    ],
)

cc_library(
    name = "llvm_lexer_headers",
    hdrs = glob(
        [
            "llvm/include/llvm/**/*.h",
            "llvm/include/llvm/**/*.def",
            "llvm/include/llvm-c/**/*.h",
        ],
        exclude = ["llvm/include/llvm/Config/*"],
    ),
    includes = ["llvm/include"],
    deps = [":llvm_config"],
)

cc_library(
    name = "llvm_lexer_llvm_min",
    srcs = [
        "llvm/lib/Support/ABIBreak.cpp",
        "llvm/lib/Support/ConvertUTF.cpp",
        "llvm/lib/Support/MemAlloc.cpp",
        "llvm/lib/Support/NativeFormatting.cpp",
        "llvm/lib/Support/SmallVector.cpp",
        "llvm/lib/Support/StringMap.cpp",
        "llvm/lib/Support/StringRef.cpp",
        "llvm/lib/Support/UnicodeNameToCodepoint.cpp",
        "llvm/lib/Support/UnicodeNameToCodepointGenerated.cpp",
        "llvm/lib/Support/raw_ostream.cpp",
        "llvm/lib/Support/xxhash.cpp",
    ],
    hdrs = glob([
        "llvm/lib/Support/*.h",
        "llvm/lib/Support/*.inc",
        "llvm/lib/Support/Unix/*.h",
        "llvm/lib/Support/Unix/*.inc",
    ]),
    copts = [
        "-std=c++17",
        "-DNDEBUG",
        "-ffunction-sections",
        "-fdata-sections",
        "-fno-exceptions",
        "-fno-rtti",
    ],
    includes = ["llvm/include"],
    linkopts = ["-Wl,--gc-sections"],
    deps = [
        ":llvm_config",
        ":llvm_lexer_headers",
    ],
)

cc_library(
    name = "clang_config",
    hdrs = [
        "clang/include/clang/Basic/Version.inc",
        "clang/include/clang/Config/config.h",
    ],
    includes = ["clang/include"],
    deps = [":llvm_config"],
)

cc_library(
    name = "clang_lexer_min",
    srcs = [
        "clang/lib/Lex/Lexer.cpp",
        "clang/lib/Lex/PreprocessorLexer.cpp",
        "clang/lib/Basic/CharInfo.cpp",
        "clang/lib/Basic/LangOptions.cpp",
        "clang/lib/Basic/LangStandards.cpp",
        "clang/lib/Basic/TokenKinds.cpp",
    ],
    hdrs = glob(
        [
            "clang/include/clang/**/*.h",
            "clang/include/clang/**/*.def",
            "clang/include/clang/Basic/AllDiagnosticKinds.inc",
            "clang/include_overlay/clang/Basic/*.inc",
            "clang/lib/Lex/*.h",
            "clang/lib/Basic/*.h",
        ],
        exclude = ["clang/include/clang/Config/*"],
    ),
    copts = [
        "-std=c++17",
        "-DNDEBUG",
        "-ffunction-sections",
        "-fdata-sections",
        "-fno-exceptions",
        "-fno-rtti",
    ],
    includes = [
        "clang/include",
        "clang/include_overlay",
    ],
    linkopts = ["-Wl,--gc-sections"],
    deps = [
        ":clang_config",
        ":llvm_config",
        ":llvm_lexer_headers",
        ":llvm_lexer_llvm_min",
    ],
)
""" % (major, minor, patch, version)


def _render_vars_bzl(settings):
    content = ""
    for key in _VERSION_KEYS:
        content += '%s = "%s"\n' % (key, settings[key])
    content += "\nllvm_vars = {\n"
    for key in _VERSION_KEYS:
        content += '    "%s": "%s",\n' % (key, settings[key])
    content += "}\n"
    return content


def _render_workspace_root_bzl():
    return """def _workspace_root_impl(ctx):
    return [
        platform_common.TemplateVariableInfo({
            "WORKSPACE_ROOT": ctx.label.workspace_root,
        }),
    ]

workspace_root = rule(
    implementation = _workspace_root_impl,
    attrs = {},
)
"""


def _render_clang_version_inc(settings):
    major = settings["LLVM_VERSION_MAJOR"]
    minor = settings["LLVM_VERSION_MINOR"]
    patch = settings["LLVM_VERSION_PATCH"]
    version = settings["PACKAGE_VERSION"]
    return """#define CLANG_VERSION %s
#define CLANG_VERSION_MAJOR %s
#define CLANG_VERSION_MAJOR_STRING "%s"
#define CLANG_VERSION_MINOR %s
#define CLANG_VERSION_PATCHLEVEL %s
#define MAX_CLANG_ABI_COMPAT_VERSION %s
#define CLANG_VERSION_STRING "%s"
""" % (version, major, major, minor, patch, major, version)


def _strip_upstream_build_files(ctx):
    stack = [ctx.path(".")]
    for _ in range(_MAX_DIRECTORIES):
        if not stack:
            return
        directory = stack.pop()
        for entry in directory.readdir():
            if entry.is_dir:
                stack.append(entry)
            elif entry.basename == "BUILD.bazel" or entry.basename == "BUILD":
                ctx.delete(entry)
    fail("third_party/llvm-clang: repository contains more than %d directories" % _MAX_DIRECTORIES)


def _install_static_config_headers(ctx):
    overlay_root = ctx.path(_SOURCE_OVERLAY)
    for relative in _STATIC_CONFIG_HEADERS:
        source = overlay_root.get_child(relative)
        if not source.exists:
            fail("third_party/llvm-clang: missing source config header %s" % relative)
        ctx.file(relative, ctx.read(source))


def _install_overlay(ctx):
    for dest, label in _OVERLAY_ENTRIES:
        ctx.file(dest, ctx.read(label))


def _install_target_defs(ctx):
    for name, macro, placeholder, targets in _TARGET_DEFS:
        template = ctx.read("llvm/include/llvm/Config/%s.def.in" % name)
        if placeholder not in template:
            fail("third_party/llvm-clang: missing placeholder %s in %s.def.in" % (placeholder, name))
        replacement = "\n".join(["LLVM_%s(%s)\n" % (macro, target) for target in targets])
        ctx.file("llvm/include/llvm/Config/%s.def" % name, template.replace(placeholder, replacement))


def _install_abi_breaking(ctx):
    content = ctx.read("llvm/include/llvm/Config/abi-breaking.h.cmake")
    content = content.replace("#cmakedefine01 LLVM_ENABLE_REVERSE_ITERATION", "#define LLVM_ENABLE_REVERSE_ITERATION 0")
    content = content.replace("#cmakedefine01 LLVM_ENABLE_ABI_BREAKING_CHECKS", "#define LLVM_ENABLE_ABI_BREAKING_CHECKS 0")
    ctx.file("llvm/include/llvm/Config/abi-breaking.h", content)


def _llvm_clang_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    _strip_upstream_build_files(ctx)
    _install_static_config_headers(ctx)
    _install_overlay(ctx)
    _install_target_defs(ctx)
    _install_abi_breaking(ctx)

    settings = _llvm_settings(ctx)
    ctx.file("clang/include/clang/Basic/Version.inc", _render_clang_version_inc(settings))

    for stale in ["BUILD.bazel", "BUILD"]:
        stale_path = ctx.path(stale)
        if stale_path.exists:
            ctx.delete(stale_path)

    major = settings["LLVM_VERSION_MAJOR"]
    minor = settings["LLVM_VERSION_MINOR"]
    patch = settings["LLVM_VERSION_PATCH"]
    version = settings["PACKAGE_VERSION"]
    ctx.file("BUILD.bazel", _render_build_file(major, minor, patch, version))
    ctx.file("vars.bzl", _render_vars_bzl(settings))
    ctx.file("workspace_root.bzl", _render_workspace_root_bzl())

    return ctx.repo_metadata(reproducible = True)


_llvm_clang_archive = repository_rule(
    implementation = _llvm_clang_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the pinned LLVM/Clang sources, strips upstream Bazel BUILD files, and installs the minimal overlay.",
)


def _llvm_clang_impl_module(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _llvm_clang_archive(
                name = tag.name,
                pin = tag.pin,
            )


llvm_clang = module_extension(
    implementation = _llvm_clang_impl_module,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
