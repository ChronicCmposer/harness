"""Module extension for the pinned CPython binary distribution.

pin.json is the single source of truth for the distribution's name, version,
URL, sha256, asset, interpreter, interpreter sha256, stripped interpreter
sha256, and strip_prefix. The extension downloads the
astral-sh/python-build-standalone static-full archive, selects its install
tree, verifies the extracted interpreter against the upstream binary sha256,
strips it in place with the pinned LLVM strip tool, verifies the stripped
interpreter against the stripped binary sha256, and generates the external
repo's BUILD.bazel from code. The generated BUILD exposes the trimmed
allowlisted standard library and the stripped interpreter through the
`:interpreter`, `:stdlib`, and `:runtime_files` targets so the interpreter
keeps working after extraction and can back a Bazel Python toolchain.

Consumers wire this into MODULE.bazel:

       cpython = use_extension(
           "//third_party/cpython:cpython-module-extension.bzl",
           "cpython",
       )
       cpython.archive(name = "cpython")
       use_repo(cpython, "cpython")

Consumers then depend on //third_party/cpython:interpreter,
//third_party/cpython:stdlib, or //third_party/cpython:runtime_files;
@cpython//:interpreter, @cpython//:stdlib, and @cpython//:runtime_files are the
generated filegroups and are implementation details.

The extension is deliberately stricter than third_party/verifier.go: it requires
both `binary` and a non-empty `strip_prefix` even though the verifier treats them
as optional for non-source-only pins. That keeps this package's contract explicit:
without `binary` there is no interpreter to verify, and without `strip_prefix`
the generated filegroups cannot expose the relocatable install tree.
"""

_PIN = Label("//third_party/cpython:pin.json")
_HEX_DIGITS = "0123456789abcdef"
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

def _versioned_lib_dir(pin):
    version = pin["version"].split("+")[0]
    parts = version.split(".")
    if len(parts) < 2:
        fail("third_party/cpython/pin.json: version %r is not major.minor[.micro]" % pin["version"])
    return "lib/python%s.%s" % (parts[0], parts[1])

def _prune_stdlib(ctx, lib_dir):
    stdlib_root = ctx.path(lib_dir)
    if not stdlib_root.is_dir:
        fail("third_party/cpython: expected standard-library directory %r does not exist" % lib_dir)
    for entry in stdlib_root.readdir():
        if not entry.is_dir:
            continue
        if entry.basename in _STDLIB_PACKAGES:
            continue
        ctx.delete(entry)

def _render_build_file(binary, lib_dir):
    return """package(default_visibility = ["//visibility:public"])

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
""" % (binary, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, binary, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir, lib_dir)

def _cpython_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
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

    lib_dir = _versioned_lib_dir(pin)
    _prune_stdlib(ctx, lib_dir)

    ctx.file(
        "BUILD.bazel",
        _render_build_file(
            binary = pin["binary"],
            lib_dir = lib_dir,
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
