_PIN = Label("//third_party/rmcp:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/rmcp/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/rmcp/pin.json: field %r must be a string" % field)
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
        fail("third_party/rmcp/pin.json: source_only must be a boolean")
    if not source_only:
        fail("third_party/rmcp/pin.json: rmcp is a source-only pin")
    if "binary" in pin:
        fail("third_party/rmcp/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/rmcp/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/rmcp/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/rmcp/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/rmcp/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/rmcp/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/rmcp/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/rmcp/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/rmcp/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file(version):
    return """load("@rules_rs//rs:rust_library.bzl", "rust_library")

package(default_visibility = ["//visibility:public"])

rust_library(
    name = "rmcp",
    srcs = glob(["src/**/*.rs"]),
    compile_data = [
        "README.md",
    ],
    crate_features = [
        "base64",
        "macros",
        "schemars",
        "server",
        "server-side-http",
        "tower",
        "transport-async-rw",
        "transport-streamable-http-server",
        "transport-streamable-http-server-session",
        "transport-worker",
        "uuid",
    ],
    crate_name = "rmcp",
    crate_root = "src/lib.rs",
    edition = "2024",
    rustc_flags = [
        "--check-cfg=cfg(test)",
        "--check-cfg=cfg(docsrs)",
        '--check-cfg=cfg(feature, values("__reqwest","auth","auth-client-credentials-jwt","auth-enterprise-managed","base64","chrono","client","client-side-sse","default","elicitation","local","macros","request-state","reqwest","reqwest-native-tls","reqwest-tls-no-provider","schemars","server","server-side-http","skill-digest","skills-fs","tower","transport-async-rw","transport-child-process","transport-io","transport-streamable-http-client","transport-streamable-http-client-reqwest","transport-streamable-http-client-unix-socket","transport-streamable-http-server","transport-streamable-http-server-session","transport-worker","uuid","which-command"))',
    ],
    version = "%s",
    deps = [
        "@async_trait//:async_trait",
        "@base64//:base64",
        "@bytes//:bytes",
        "@futures//:futures",
        "@http//:http",
        "@http_body//:http_body",
        "@http_body_util//:http_body_util",
        "@indexmap//:indexmap",
        "@jiff//:jiff",
        "@libc//:libc",
        "@pastey//:pastey",
        "@percent_encoding//:percent_encoding",
        "@pin_project_lite//:pin_project_lite",
        "@rand//:rand",
        "@rmcp_macros//:rmcp_macros",
        "@schemars//:schemars",
        "@serde//:serde",
        "@serde_json//:serde_json",
        "@sse_stream//:sse_stream",
        "@thiserror//:thiserror",
        "@tokio//:tokio",
        "@tokio_stream//:tokio_stream",
        "@tokio_util//:tokio_util",
        "@tower_service//:tower_service",
        "@tracing//:tracing",
        "@unicode_general_category//:unicode_general_category",
        "@unicode_normalization//:unicode_normalization",
        "@uuid//:uuid",
    ],
)
""" % (version,)

def _rmcp_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.file("BUILD.bazel", _render_build_file(pin["version"]))
_rmcp_archive = repository_rule(
    implementation = _rmcp_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
)

def _rmcp_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _rmcp_archive(
                name = tag.name,
                pin = tag.pin,
            )

rmcp = module_extension(
    implementation = _rmcp_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
