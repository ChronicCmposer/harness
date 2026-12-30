"""Module extension for the pinned CPython binary distribution.

pin.json is the single source of truth for the distribution's name, version,
URL, sha256, asset, interpreter, interpreter sha256, stripped interpreter
sha256, and strip_prefix. The extension downloads the
astral-sh/python-build-standalone static-full archive, selects its install
tree, verifies the extracted interpreter against the upstream binary sha256,
strips it in place with the pinned LLVM strip tool, verifies the stripped
interpreter against the stripped binary sha256, and generates the external
repo's BUILD.bazel from code. The generated BUILD exposes the trimmed
allowlisted standard library, the stripped interpreter, the Python C-API
headers, and the static libpython link closure through the `:interpreter`,
`:stdlib`, `:runtime_files`, `:python_headers`, `:libpython`, and
`:stdlib_archive` targets so the interpreter keeps working after extraction
and can back a Bazel Python toolchain or an embedded C/Rust host. The extracted
config directory keeps lib/libpython3.15.a valid, and the pinned archive's
build-tree static dependency archives and HACL objects are extracted into
build_libs so the static libpython archive links hermetically. The
`:stdlib_archive` target packs the pruned standard library into a
deterministic zip for embedding in a self-contained runtime.

Consumers wire this into MODULE.bazel:

       cpython = use_extension(
           "//third_party/cpython:cpython-module-extension.bzl",
           "cpython",
       )
       cpython.archive(name = "cpython")
       use_repo(cpython, "cpython")

Consumers then depend on //third_party/cpython:interpreter,
//third_party/cpython:stdlib, //third_party/cpython:runtime_files,
//third_party/cpython:python_headers, //third_party/cpython:libpython, or
//third_party/cpython:stdlib_archive; @cpython//:interpreter,
@cpython//:stdlib, @cpython//:runtime_files, @cpython//:python_headers,
@cpython//:libpython, and @cpython//:stdlib_archive are the generated targets
and are implementation details.

The extension is deliberately stricter than third_party/verifier.go: it requires
both `binary` and a non-empty `strip_prefix` even though the verifier treats them
as optional for non-source-only pins. That keeps this package's contract explicit:
without `binary` there is no interpreter to verify, and without `strip_prefix`
the generated filegroups cannot expose the relocatable install tree.
"""

_PIN = Label("//third_party/cpython:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_DIGITS = "0123456789"
_WHITESPACE = " \t\r\n"
_BINARY_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-"
_STDLIB_PACKAGES = [
    "__phello__",
    "_pyrepl",
    "asyncio",
    "collections",
    "compression",
    "concurrent",
    "ctypes",
    "curses",
    "dbm",
    "email",
    "encodings",
    "html",
    "http",
    "importlib",
    "json",
    "lib-dynload",
    "logging",
    "multiprocessing",
    "pathlib",
    "re",
    "sqlite3",
    "string",
    "sysconfig",
    "tomllib",
    "unittest",
    "urllib",
    "venv",
    "wsgiref",
    "xml",
    "xmlrpc",
    "zipfile",
    "zoneinfo",
]

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/cpython/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/cpython/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _first_token(value):
    for index, character in enumerate(value.elems()):
        if character in _WHITESPACE:
            return value[:index]
    return value

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _validate_binary(pin):
    binary = pin["binary"]
    if "/" in binary or "\\" in binary:
        fail("third_party/cpython/pin.json: binary %r must be a bare filename" % binary)
    if binary in ("", ".", ".."):
        fail("third_party/cpython/pin.json: binary %r must not be empty, '.' or '..'" % binary)
    if binary.startswith("-"):
        fail("third_party/cpython/pin.json: binary %r must not start with '-'" % binary)
    for ch in binary.elems():
        if ch not in _BINARY_CHARS:
            fail("third_party/cpython/pin.json: binary %r may contain only [A-Za-z0-9._-]" % binary)
    return binary

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary", "binary_sha256", "stripped_binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/cpython/pin.json: upstream %r is not https" % pin["upstream"])

    if not _is_lower_hex(pin["sha256"]) or len(pin["sha256"]) != 64:
        fail("third_party/cpython/pin.json: sha256 %r is not 64 lowercase hex digits" % pin["sha256"])

    if not _is_lower_hex(pin["binary_sha256"]) or len(pin["binary_sha256"]) != 64:
        fail("third_party/cpython/pin.json: binary_sha256 %r is not 64 lowercase hex digits" % pin["binary_sha256"])

    if not _is_lower_hex(pin["stripped_binary_sha256"]) or len(pin["stripped_binary_sha256"]) != 64:
        fail(
            "third_party/cpython/pin.json: stripped_binary_sha256 %r is not 64 lowercase hex digits" %
            pin["stripped_binary_sha256"],
        )

    _validate_binary(pin)

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/cpython/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    if "strip_prefix" not in pin:
        fail("third_party/cpython/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/cpython/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/cpython/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/cpython/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _sha256_of(ctx, path):
    if not ctx.path(path).exists:
        fail(
            ("third_party/cpython: expected extracted interpreter %r does not exist; " +
             "check pin.json binary/strip_prefix and the archive contents") % path,
        )
    for command in (["sha256sum", path], ["shasum", "-a", "256", path]):
        result = ctx.execute(command)
        if result.return_code != 0:
            continue
        output = result.stdout.strip()
        if output == "":
            fail("third_party/cpython: hashing tool produced no output for %r" % path)
        digest = _first_token(output)
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/cpython: hashing tool returned malformed digest %r for %r" % (digest, path))
        return digest
    fail("third_party/cpython: unable to compute sha256 of %r" % path)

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
            "third_party/cpython: strip_tool %r is not a file and has no alias declaration" %
            ctx.attr.strip_tool,
        )
    actual_marker = 'actual = "'
    actual_at = wrapper.find(actual_marker, name_at)
    if actual_at < 0:
        fail(
            "third_party/cpython: strip_tool alias %r has no actual target" %
            ctx.attr.strip_tool,
        )
    actual_start = actual_at + len(actual_marker)
    actual_end = wrapper.find('"', actual_start)
    if actual_end < 0:
        fail(
            "third_party/cpython: strip_tool alias %r has a malformed actual target" %
            ctx.attr.strip_tool,
        )
    resolved = ctx.path(Label(wrapper[actual_start:actual_end]))
    if not resolved.exists:
        fail(
            "third_party/cpython: resolved strip_tool %r does not exist" %
            wrapper[actual_start:actual_end],
        )
    return resolved

def _python_version_parts(pin):
    version = pin["version"].split("+")[0]
    parts = version.split(".")
    if len(parts) != 3:
        fail("third_party/cpython/pin.json: version %r is not major.minor.micro" % pin["version"])
    for part in parts:
        if part == "":
            fail("third_party/cpython/pin.json: version %r has an empty component" % pin["version"])
        for ch in part.elems():
            if ch not in _DIGITS:
                fail("third_party/cpython/pin.json: version %r has a non-numeric component" % pin["version"])
    return parts

def _versioned_lib_version(pin):
    version = pin["version"].split("+")[0]
    parts = version.split(".")
    if len(parts) < 2:
        fail("third_party/cpython/pin.json: version %r is not major.minor[.micro]" % pin["version"])
    return "%s.%s" % (parts[0], parts[1])

def _prune_stdlib(ctx, lib_dir, config_prefix, include_dir, libpython_path):
    stdlib_root = ctx.path(lib_dir)
    if not stdlib_root.is_dir:
        fail("third_party/cpython: expected standard-library directory %r does not exist" % lib_dir)
    archive_name = libpython_path.split("/")[-1]
    preserved_config = False
    for entry in stdlib_root.readdir():
        if not entry.is_dir:
            continue
        if entry.basename in _STDLIB_PACKAGES:
            continue
        if entry.basename.startswith(config_prefix):
            if entry.get_child(archive_name).exists:
                preserved_config = True
            continue
        ctx.delete(entry)
    if not preserved_config:
        fail(
            "third_party/cpython: expected %s/%s-* to contain %s" % (
                lib_dir,
                config_prefix,
                archive_name,
            ),
        )
    if not ctx.path(include_dir).is_dir:
        fail("third_party/cpython: expected header directory %r does not exist" % include_dir)
    if not ctx.path(libpython_path).exists:
        fail("third_party/cpython: expected static library %r does not exist" % libpython_path)

def _render_build_file(binary, lib_dir, include_dir, libpython_path):
    return """load("@//third_party/cpython:stdlib_archive.bzl", "stdlib_archive")
load("@rules_cc//cc:cc_import.bzl", "cc_import")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

exports_files(
    ["version.bzl", "version.rs"],
    visibility = ["//visibility:public"],
)

filegroup(
    name = "interpreter",
    srcs = ["bin/%s"],
    visibility = ["//visibility:public"],
)

filegroup(
    name = "stdlib",
    srcs = glob(
        [
            "%s/*",
            "%s/__phello__/**",
            "%s/_pyrepl/**",
            "%s/asyncio/**",
            "%s/collections/**",
            "%s/compression/**",
            "%s/concurrent/**",
            "%s/ctypes/**",
            "%s/curses/**",
            "%s/dbm/**",
            "%s/email/**",
            "%s/encodings/**",
            "%s/html/**",
            "%s/http/**",
            "%s/importlib/**",
            "%s/json/**",
            "%s/lib-dynload/**",
            "%s/logging/**",
            "%s/multiprocessing/**",
            "%s/pathlib/**",
            "%s/re/**",
            "%s/sqlite3/**",
            "%s/string/**",
            "%s/sysconfig/**",
            "%s/tomllib/**",
            "%s/unittest/**",
            "%s/urllib/**",
            "%s/venv/**",
            "%s/wsgiref/**",
            "%s/xml/**",
            "%s/xmlrpc/**",
            "%s/zipfile/**",
            "%s/zoneinfo/**",
        ],
    ),
    visibility = ["//visibility:public"],
)

filegroup(
    name = "runtime_files",
    srcs = glob(
        [
            "bin/%s",
            "%s/*",
            "%s/__phello__/**",
            "%s/_pyrepl/**",
            "%s/asyncio/**",
            "%s/collections/**",
            "%s/compression/**",
            "%s/concurrent/**",
            "%s/ctypes/**",
            "%s/curses/**",
            "%s/dbm/**",
            "%s/email/**",
            "%s/encodings/**",
            "%s/html/**",
            "%s/http/**",
            "%s/importlib/**",
            "%s/json/**",
            "%s/lib-dynload/**",
            "%s/logging/**",
            "%s/multiprocessing/**",
            "%s/pathlib/**",
            "%s/re/**",
            "%s/sqlite3/**",
            "%s/string/**",
            "%s/sysconfig/**",
            "%s/tomllib/**",
            "%s/unittest/**",
            "%s/urllib/**",
            "%s/venv/**",
            "%s/wsgiref/**",
            "%s/xml/**",
            "%s/xmlrpc/**",
            "%s/zipfile/**",
            "%s/zoneinfo/**",
        ],
        exclude = [
            "BUILD.bazel",
            "REPO.bazel",
        ],
    ),
    visibility = ["//visibility:public"],
)

cc_library(
    name = "python_headers",
    hdrs = glob(["%s/**"]),
    includes = ["%s"],
    linkstatic = True,
    visibility = ["//visibility:public"],
)

cc_import(
    name = "libpython_archive",
    static_library = "%s",
    visibility = ["//visibility:public"],
)

cc_import(
    name = "hacl",
    objects = [
        "build_libs/hacl/Hacl_HMAC.o",
        "build_libs/hacl/Hacl_Hash_Blake2b.o",
        "build_libs/hacl/Hacl_Hash_Blake2s.o",
        "build_libs/hacl/Hacl_Hash_MD5.o",
        "build_libs/hacl/Hacl_Hash_SHA1.o",
        "build_libs/hacl/Hacl_Hash_SHA2.o",
        "build_libs/hacl/Hacl_Hash_SHA3.o",
        "build_libs/hacl/Hacl_Streaming_HMAC.o",
        "build_libs/hacl/Lib_Memzero0.o",
    ],
)

cc_import(
    name = "dep_ssl",
    static_library = "build_libs/libssl.a",
)

cc_import(
    name = "dep_crypto",
    static_library = "build_libs/libcrypto.a",
)

cc_import(
    name = "dep_z",
    static_library = "build_libs/libz.a",
)

cc_import(
    name = "dep_expat",
    static_library = "build_libs/libexpat.a",
)

cc_import(
    name = "dep_bz2",
    static_library = "build_libs/libbz2.a",
)

cc_import(
    name = "dep_lzma",
    static_library = "build_libs/liblzma.a",
)

cc_import(
    name = "dep_zstd",
    static_library = "build_libs/libzstd.a",
)

cc_import(
    name = "dep_sqlite3",
    static_library = "build_libs/libsqlite3.a",
)

cc_import(
    name = "dep_mpdec",
    static_library = "build_libs/libmpdec.a",
)

cc_import(
    name = "dep_ffi",
    static_library = "build_libs/libffi.a",
)

cc_import(
    name = "dep_ncursesw",
    static_library = "build_libs/libncursesw.a",
)

cc_import(
    name = "dep_panelw",
    static_library = "build_libs/libpanelw.a",
)

cc_import(
    name = "dep_edit",
    static_library = "build_libs/libedit.a",
)

cc_import(
    name = "dep_db",
    static_library = "build_libs/libdb.a",
)

cc_import(
    name = "dep_uuid",
    static_library = "build_libs/libuuid.a",
)

cc_import(
    name = "dep_tcl",
    static_library = "build_libs/libtcl9.0.a",
)

cc_import(
    name = "dep_tcltk",
    static_library = "build_libs/libtcl9tk9.0.a",
)

cc_import(
    name = "dep_xft",
    static_library = "build_libs/libXft.a",
)

cc_import(
    name = "dep_xrender",
    static_library = "build_libs/libXrender.a",
)

cc_import(
    name = "dep_fontconfig",
    static_library = "build_libs/libfontconfig.a",
)

cc_import(
    name = "dep_freetype",
    static_library = "build_libs/libfreetype.a",
)

cc_import(
    name = "dep_x11",
    static_library = "build_libs/libX11.a",
)

cc_import(
    name = "dep_xcb",
    static_library = "build_libs/libxcb.a",
)

cc_import(
    name = "dep_xau",
    static_library = "build_libs/libXau.a",
)

cc_library(
    name = "libpython",
    deps = [
        ":libpython_archive",
        ":python_headers",
        ":hacl",
        ":dep_ssl",
        ":dep_crypto",
        ":dep_z",
        ":dep_expat",
        ":dep_bz2",
        ":dep_lzma",
        ":dep_zstd",
        ":dep_sqlite3",
        ":dep_mpdec",
        ":dep_ffi",
        ":dep_tcltk",
        ":dep_tcl",
        ":dep_xft",
        ":dep_xrender",
        ":dep_fontconfig",
        ":dep_freetype",
        ":dep_x11",
        ":dep_xcb",
        ":dep_xau",
        ":dep_db",
        ":dep_uuid",
        ":dep_edit",
        ":dep_panelw",
        ":dep_ncursesw",
    ],
    linkstatic = True,
    visibility = ["//visibility:public"],
)

stdlib_archive(
    name = "stdlib_archive",
    srcs = [":stdlib"],
    strip_prefix = "%s",
    visibility = ["//visibility:public"],
)

stdlib_archive(
    name = "stdlib_archive_rebuild",
    srcs = [":stdlib"],
    strip_prefix = "%s",
    visibility = ["//visibility:public"],
)
""" % (binary, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, binary, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, include_dir, include_dir, libpython_path, lib_dir, lib_dir)

def _cpython_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version_parts = _python_version_parts(pin)
    version = "%s.%s.%s" % (version_parts[0], version_parts[1], version_parts[2])

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = "python/build/lib",
        output = "build_libs",
    )
    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = "python/build/Modules/_hacl",
        output = "build_libs/hacl",
    )

    binary_path = "bin/" + pin["binary"]
    actual_sha256 = _sha256_of(ctx, binary_path)
    if actual_sha256 != pin["binary_sha256"]:
        fail(
            "third_party/cpython: binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary_path,
                pin["binary_sha256"],
                actual_sha256,
            ),
        )

    strip_result = ctx.execute([
        str(_strip_tool_path(ctx)),
        "--strip-all",
        str(ctx.path(binary_path)),
    ])
    if strip_result.return_code != 0:
        fail(
            "third_party/cpython: llvm-strip failed for %r: %s" % (
                binary_path,
                strip_result.stderr,
            ),
        )

    stripped_sha256 = _sha256_of(ctx, binary_path)
    if stripped_sha256 != pin["stripped_binary_sha256"]:
        fail(
            "third_party/cpython: stripped_binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary_path,
                pin["stripped_binary_sha256"],
                stripped_sha256,
            ),
        )

    lib_version = _versioned_lib_version(pin)
    lib_dir = "lib/python%s" % lib_version
    include_dir = "include/python%s" % lib_version
    libpython_path = "lib/libpython%s.a" % lib_version
    config_prefix = "config-%s-" % lib_version
    _prune_stdlib(ctx, lib_dir, config_prefix, include_dir, libpython_path)

    ctx.file(
        "version.bzl",
        """PYTHON_VERSION = "%s"
PYTHON_VERSION_MAJOR = "%s"
PYTHON_VERSION_MINOR = "%s"
PYTHON_VERSION_MICRO = "%s"
""" % (version, version_parts[0], version_parts[1], version_parts[2]),
    )
    ctx.file(
        "version.rs",
        'pub const SUPPORTED_VERSION: &str = "%s";\n' % version,
    )
    ctx.file(
        "BUILD.bazel",
        _render_build_file(
            binary = pin["binary"],
            lib_dir = lib_dir,
            include_dir = include_dir,
            libpython_path = libpython_path,
        ),
    )

_cpython_archive = repository_rule(
    implementation = _cpython_archive_impl,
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
    doc = "Fetches the binary distribution pinned in pin.json, strips the interpreter, and generates BUILD.bazel.",
)

def _cpython_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _cpython_archive(
                name = tag.name,
                pin = tag.pin,
            )

cpython = module_extension(
    implementation = _cpython_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
