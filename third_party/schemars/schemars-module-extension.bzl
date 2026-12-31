_PIN = Label("//third_party/schemars:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/schemars/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/schemars/pin.json: field %r must be a string" % field)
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
        fail("third_party/schemars/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/schemars/pin.json: schemars is a source-only pin")
    if "binary" in pin:
        fail("third_party/schemars/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/schemars/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/schemars/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/schemars/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/schemars/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/schemars/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/schemars/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/schemars/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/schemars/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "schemars",
    srcs = glob(["src/**/*.rs"]),
    crate_features = [
        "derive",
        "schemars_derive",
        "std",
    ],
    compile_data = ["README.md"],
    crate_name = "schemars",
    crate_root = "src/lib.rs",
    edition = "2021",
    rustc_flags = [
        "--check-cfg=cfg(test)",
        '--check-cfg=cfg(feature, values("_ui_test","arrayvec07","bigdecimal04","bytes1","chrono04","default","derive","either1","indexmap2","jiff02","preserve_order","raw_value","rust_decimal1","schemars_derive","semver1","smallvec1","smol_str02","smol_str03","std","url2","uuid1"))',
    ],
    version = "%s",
    deps = [
        "@dyn_clone//:dyn_clone",
        "@ref_cast//:ref_cast",
        "@schemars_derive//:schemars_derive",
        "@serde//:serde",
        "@serde_json//:serde_json",
    ],
)
""" % (version,)

def _schemars_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(pin["version"]))

_schemars_archive = repository_rule(
    implementation = _schemars_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
)

def _schemars_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _schemars_archive(
                name = tag.name,
                pin = tag.pin,
            )

schemars = module_extension(
    implementation = _schemars_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
