"""Module extension for the pinned libsqlite3_sys Rust crate source archive.

third_party/libsqlite3_sys/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       libsqlite3_sys = use_extension(
           "//third_party/libsqlite3_sys:libsqlite3_sys-module-extension.bzl",
           "libsqlite3_sys",
       )
       libsqlite3_sys.archive(name = "libsqlite3_sys")
       use_repo(libsqlite3_sys, "libsqlite3_sys")

Consumers then depend on //third_party/libsqlite3_sys:libsqlite3_sys or @libsqlite3_sys//:libsqlite3_sys.
"""

_PIN = Label("//third_party/libsqlite3_sys:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/libsqlite3_sys/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/libsqlite3_sys/pin.json: field %r must be a string" % field)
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
        fail("third_party/libsqlite3_sys/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/libsqlite3_sys/pin.json: libsqlite3_sys is a source-only pin")
    if "binary" in pin:
        fail("third_party/libsqlite3_sys/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/libsqlite3_sys/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/libsqlite3_sys/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/libsqlite3_sys/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/libsqlite3_sys/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/libsqlite3_sys/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/libsqlite3_sys/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/libsqlite3_sys/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/libsqlite3_sys/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_cc//cc:defs.bzl", "cc_library")
load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "libsqlite3_sys",
    srcs = glob(["src/**/*.rs"]),
    compile_data = glob(["**"], exclude = ["src/**/*.rs", "BUILD.bazel"]),
    crate_features = ["bundled", "bundled_bindings", "min_sqlite_version_3_45_3"],
    crate_name = "libsqlite3_sys",
    edition = "2024",
    rustc_flags = [
        "--cap-lints=allow",
        '--check-cfg=cfg(feature, values("bindgen","buildtime_bindgen","bundled","bundled-sqlcipher","bundled-sqlcipher-vendored-openssl","bundled-wasm","bundled-windows","bundled_bindings","cc","column_metadata","default","in_gecko","loadable_extension","min_sqlite_version_3_45_3","openssl-sys","pkg-config","prettyplease","preupdate_hook","quote","session","sqlcipher","syn","unlock_notify","vcpkg","wasm-bindgen","wasm32-wasi-vfs","with-asan"))',
        "--check-cfg=cfg(test)",
    ],
    version = "%s",
)

filegroup(
    name = "sqlite3_sources",
    srcs = ["sqlite3/sqlite3.c", "sqlite3/sqlite3.h", "sqlite3/sqlite3ext.h"],
)

cc_library(
    name = "sqlite3_native",
    srcs = [":sqlite3_sources"],
    copts = [
        "-w",
        "-DSQLITE_CORE",
        "-DSQLITE_DEFAULT_FOREIGN_KEYS=1",
        "-DSQLITE_DEFAULT_MEMSTATUS=0",
        "-DSQLITE_ENABLE_API_ARMOR",
        "-DSQLITE_ENABLE_COLUMN_METADATA",
        "-DSQLITE_ENABLE_DBSTAT_VTAB",
        "-DSQLITE_ENABLE_FTS3",
        "-DSQLITE_ENABLE_FTS3_PARENTHESIS",
        "-DSQLITE_ENABLE_FTS5",
        "-DSQLITE_ENABLE_JSON1",
        "-DSQLITE_ENABLE_LOAD_EXTENSION=1",
        "-DSQLITE_ENABLE_RTREE",
        "-DSQLITE_ENABLE_STAT4",
        "-DSQLITE_SOUNDEX",
        "-DSQLITE_THREADSAFE=1",
        "-DSQLITE_USE_URI",
        "-DHAVE_USLEEP=1",
        "-DHAVE_ISNAN",
        "-D_POSIX_THREAD_SAFE_FUNCTIONS",
    ],
    linkstatic = True,
)
""" % (version,)

def _libsqlite3_sys_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.patch(Label("//third_party/libsqlite3_sys:patches/libsqlite3_sys_bindgen_include.patch"), strip = 1)
    ctx.file("BUILD.bazel", _render_build_file(version))
_libsqlite3_sys_archive = repository_rule(
    implementation = _libsqlite3_sys_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the libsqlite3_sys crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _libsqlite3_sys_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _libsqlite3_sys_archive(
                name = tag.name,
                pin = tag.pin,
            )

libsqlite3_sys = module_extension(
    implementation = _libsqlite3_sys_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
