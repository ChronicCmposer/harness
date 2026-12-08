"""Module extension for the pinned CPython binary distribution.

pin.json is the single source of truth for the distribution's name, version,
URL, sha256, asset, interpreter, interpreter sha256, and strip_prefix. The
extension downloads the astral-sh/python-build-standalone install_only archive,
strips its top-level directory, verifies the extracted interpreter, and
generates the external repo's BUILD.bazel from code. The generated BUILD exposes
the whole relocatable install tree (bin/, lib/, include/, share/) plus narrowed
`:interpreter` and `:runtime_files` targets so the interpreter keeps working
after extraction and can back a Bazel Python toolchain.

Consumers wire this into MODULE.bazel:

       cpython = use_extension(
           "//third_party/cpython:cpython-module-extension.bzl",
           "cpython",
       )
       cpython.archive(name = "cpython")
       use_repo(cpython, "cpython")

Consumers then depend on //third_party/cpython:cpython;
@cpython//:cpython is the generated filegroup of the install tree and is an
implementation detail.

The extension is deliberately stricter than third_party/verifier.go: it requires
both `binary` and a non-empty `strip_prefix` even though the verifier treats them
as optional for non-source-only pins. That keeps this package's contract explicit:
without `binary` there is no interpreter to verify, and without `strip_prefix`
the generated filegroup cannot be the relocatable install tree.
"""

_PIN = Label("//third_party/cpython:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_WHITESPACE = " \t\r\n"
_BINARY_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-"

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
    # Drop any query or fragment before taking the final path segment, matching
    # the verifier's upstreamBasename.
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

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/cpython/pin.json: upstream %r is not https" % pin["upstream"])

    if not _is_lower_hex(pin["sha256"]) or len(pin["sha256"]) != 64:
        fail("third_party/cpython/pin.json: sha256 %r is not 64 lowercase hex digits" % pin["sha256"])

    if not _is_lower_hex(pin["binary_sha256"]) or len(pin["binary_sha256"]) != 64:
        fail("third_party/cpython/pin.json: binary_sha256 %r is not 64 lowercase hex digits" % pin["binary_sha256"])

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

def _versioned_lib_dir(pin):
    # pin.json records the release version (e.g. "3.15.2+20261201"); the
    # standard library lives under lib/python<major>.<minor>/.
    version = pin["version"].split("+")[0]
    parts = version.split(".")
    if len(parts) < 2:
        fail("third_party/cpython/pin.json: version %r is not major.minor[.micro]" % pin["version"])
    return "lib/python%s.%s" % (parts[0], parts[1])

def _render_build_file(binary, lib_dir):
    # The relocatable install tree is exposed in three pieces:
    #   * :interpreter  - exactly the launcher, so py_runtime can point at a
    #     single-file interpreter.
    #   * :runtime_files - only bin/ and the standard library. bin/ and lib/
    #     stay siblings so the archive's $ORIGIN/../lib RPATH still resolves.
    #   * :cpython       - the whole install tree, kept for existing consumers.
    #
    # The smoke genrule stages the whole tree so it can import from the standard
    # library (not just run --version). It executes a target-arch interpreter on
    # the exec host, so it is gated on linux/aarch64 for both exec and target:
    # cross-building must not select it.
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "interpreter",
    srcs = ["bin/%s"],
    visibility = ["//visibility:public"],
)

filegroup(
    name = "runtime_files",
    srcs = glob(
        [
            "bin/**",
            "%s/**",
        ],
        exclude = [
            "BUILD.bazel",
            "REPO.bazel",
        ],
    ),
    visibility = ["//visibility:public"],
)

filegroup(
    name = "cpython",
    srcs = glob(
        ["**"],
        exclude = [
            "BUILD.bazel",
            "REPO.bazel",
        ],
    ),
    visibility = ["//visibility:public"],
)

# Runs the interpreter against the staged install tree so a build proves both
# that the launcher loads and that the standard library is present and usable.
# PYTHONDONTWRITEBYTECODE keeps the extracted tree free of __pycache__ writes.
# Caveat: the pinned interpreter is dynamically linked against the exec host's
# aarch64 glibc/loader, which is not vendored here, so this smoke is not fully
# hermetic; it must run on a compatible aarch64 exec host.
genrule(
    name = "version_check",
    srcs = glob(
        ["**"],
        exclude = [
            "BUILD.bazel",
            "REPO.bazel",
        ],
    ),
    outs = ["version.txt"],
    cmd = "PYTHONDONTWRITEBYTECODE=1 $(location bin/%s) -c 'import sys; print(sys.version)' > $@ && grep -qE '^3[.]15[.]2([^0-9]|$$)' $@",
    exec_compatible_with = [
        "@platforms//os:linux",
        "@platforms//cpu:aarch64",
    ],
    target_compatible_with = [
        "@platforms//os:linux",
        "@platforms//cpu:aarch64",
    ],
    visibility = ["//visibility:public"],
)
""" % (binary, lib_dir, binary)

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

    ctx.file(
        "BUILD.bazel",
        _render_build_file(
            binary = pin["binary"],
            lib_dir = _versioned_lib_dir(pin),
        ),
    )

_cpython_archive = repository_rule(
    implementation = _cpython_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the binary distribution pinned in pin.json and generates BUILD.bazel.",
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
