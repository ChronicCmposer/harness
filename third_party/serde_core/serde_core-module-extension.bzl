"""Module extension for the pinned serde_core Rust crate source archive.

third_party/serde_core/pin.json is the single source of truth for the crate's name,
version, upstream URL, sha256, and strip_prefix. The extension downloads the
pinned crates.io archive, strips its top-level directory, and generates the
external repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       serde_core = use_extension(
           "//third_party/serde_core:serde_core-module-extension.bzl",
           "serde_core",
       )
       serde_core.archive(name = "serde_core")
       use_repo(serde_core, "serde_core")

Consumers then depend on //third_party/serde_core:serde_core or @serde_core//:serde_core.
"""

_PIN = Label("//third_party/serde_core:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/serde_core/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/serde_core/pin.json: field %r must be a string" % field)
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
        fail("third_party/serde_core/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/serde_core/pin.json: serde_core is a source-only pin")
    if "binary" in pin:
        fail("third_party/serde_core/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/serde_core/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/serde_core/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/serde_core/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/serde_core/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/serde_core/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/serde_core/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/serde_core/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/serde_core/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin


def _version_patch(version, name):
    parts = version.split(".")
    if len(parts) < 3:
        fail("third_party/serde_core/pin.json: crate %r version %r has no numeric patch component" % (name, version))
    patch = parts[2]
    for sep in ["-", "+"]:
        if sep in patch:
            patch = patch.split(sep)[0]
    if not patch.isdigit():
        fail("third_party/serde_core/pin.json: crate %r version %r has a non-numeric patch component %r" % (name, version, patch))
    return patch

def _render_overlay(content, version, name):
    token = "{{version_patch}}"
    if token in content:
        content = content.replace(token, _version_patch(version, name))
    start = content.find("{{")
    if start >= 0:
        fail("third_party/serde_core/pin.json: crate %r overlay has an unresolved token at offset %d" % (name, start))
    return content

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "serde_core",
    srcs = glob(["src/**/*.rs"]),
    crate_features = [
        "std",
        "result",
        "rc",
    ],
    crate_name = "serde_core",
    crate_root = "src/lib.rs",
    edition = "2021",
    rustc_flags = [
        "--check-cfg=cfg(docsrs)",
        '--check-cfg=cfg(feature, values("alloc","default","derive","rc","result","std","unstable"))',
        "--check-cfg=cfg(if_docsrs_then_no_serde_core)",
        "--check-cfg=cfg(no_core_cstr)",
        "--check-cfg=cfg(no_core_error)",
        "--check-cfg=cfg(no_core_net)",
        "--check-cfg=cfg(no_core_num_saturating)",
        "--check-cfg=cfg(no_diagnostic_namespace)",
        "--check-cfg=cfg(no_serde_derive)",
        "--check-cfg=cfg(no_std_atomic)",
        "--check-cfg=cfg(no_std_atomic64)",
        "--check-cfg=cfg(no_target_has_atomic)",
    ],
    version = "%s",
)
""" % (version,)

def _serde_core_archive_impl(ctx):
    pin = _parse_pin(ctx)
    version = pin["version"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.patch(Label("//third_party/serde_core:patches/serde_core_private_include.patch"), strip = 1)
    ctx.file("src/private_build.rs", _render_overlay(ctx.read(Label("//third_party/serde_core:overlays/private.rs")), version, pin["name"]))
    ctx.file("BUILD.bazel", _render_build_file(version))
_serde_core_archive = repository_rule(
    implementation = _serde_core_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Fetches the serde_core crate archive pinned in pin.json and generates BUILD.bazel.",
)

def _serde_core_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _serde_core_archive(
                name = tag.name,
                pin = tag.pin,
            )

serde_core = module_extension(
    implementation = _serde_core_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
