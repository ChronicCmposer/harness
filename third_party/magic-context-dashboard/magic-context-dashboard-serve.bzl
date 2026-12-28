"""Serve-only overlay repository for the pinned Magic Context dashboard archive."""

_HEX_DIGITS = "0123456789abcdef"

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _serve_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))
    for field in ["upstream", "sha256", "strip_prefix"]:
        value = pin.get(field)
        if type(value) != "string" or value == "":
            fail("third_party/magic-context-dashboard/pin.json: missing required field %r" % field)
    if not pin["upstream"].startswith("https://"):
        fail("third_party/magic-context-dashboard/pin.json: upstream %r is not https" % pin["upstream"])
    sha256 = pin["sha256"]
    if len(sha256) != 64 or not _is_lower_hex(sha256):
        fail("third_party/magic-context-dashboard/pin.json: sha256 %r is not 64 lowercase hex digits" % sha256)
    strip_prefix = pin["strip_prefix"]
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/magic-context-dashboard/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/magic-context-dashboard/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)
    return pin

def _render_serve_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "lib_srcs",
    srcs = glob(
        ["packages/dashboard/src-tauri/src/**/*.rs"],
        exclude = [
            "packages/dashboard/src-tauri/src/main.rs",
            "packages/dashboard/src-tauri/src/bin/**",
        ],
    ) + ["crates/mc-store/src/writer_diagnostics.rs"],
)

exports_files([
    "packages/dashboard/src-tauri/src/lib.rs",
    "packages/dashboard/src-tauri/src/main.rs",
])
"""

def _dashboard_serve_impl(ctx):
    pin = _serve_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        type = "tar.gz",
    )
    ctx.patch(ctx.attr.commands_patch, strip = 1)
    ctx.patch(ctx.attr.config_patch, strip = 1)
    ctx.patch(ctx.attr.serve_patch, strip = 1)
    ctx.patch(ctx.attr.getrandom_db_patch, strip = 1)
    ctx.patch(ctx.attr.getrandom_cargo_patch, strip = 1)
    ctx.patch(ctx.attr.sha2_patch, strip = 1)
    ctx.file("packages/dashboard/src-tauri/src/main.rs", ctx.read(ctx.attr.main))
    ctx.file("BUILD.bazel", _render_serve_build_file())

_dashboard_serve = repository_rule(
    implementation = _dashboard_serve_impl,
    attrs = {
        "pin": attr.label(
            default = Label("//third_party/magic-context-dashboard:pin.json"),
            allow_single_file = True,
        ),
        "main": attr.label(
            default = Label("//third_party/magic-context-dashboard:overlay/main.rs"),
            allow_single_file = True,
        ),
        "commands_patch": attr.label(
            default = Label("//third_party/magic-context-dashboard:patches/commands.patch"),
            allow_single_file = True,
        ),
        "config_patch": attr.label(
            default = Label("//third_party/magic-context-dashboard:patches/config.patch"),
            allow_single_file = True,
        ),
        "serve_patch": attr.label(
            default = Label("//third_party/magic-context-dashboard:patches/serve_mod.patch"),
            allow_single_file = True,
        ),
        "getrandom_db_patch": attr.label(
            default = Label("//third_party/magic-context-dashboard:patches/getrandom_db.patch"),
            allow_single_file = True,
        ),
        "getrandom_cargo_patch": attr.label(
            default = Label("//third_party/magic-context-dashboard:patches/getrandom_cargo.patch"),
            allow_single_file = True,
        ),
        "sha2_patch": attr.label(
            default = Label("//third_party/magic-context-dashboard:patches/sha2_digest.patch"),
            allow_single_file = True,
        ),
    },
    doc = "Fetches the pinned Magic Context dashboard source archive and applies the serve-only Rust overlay.",
)

def dashboard_serve(name, pin):
    _dashboard_serve(name = name, pin = pin)
