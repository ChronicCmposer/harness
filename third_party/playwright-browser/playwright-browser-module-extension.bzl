"""Module extension for the pinned Playwright browser runtime.

pin.json is the single source of truth for the Chrome for Testing
chromium-headless-shell archive (URL, SHA-256, extracted binary SHA-256) and
for every Debian bookworm arm64 package supplying the headless shell's shared
library closure and the minimal DejaVu font set. The extension downloads and
SHA-256-verifies the browser archive and each `.deb`, verifies the extracted
browser binary digest, unpacks the `.deb` files with `dpkg-deb -x` (falling
back to `ar` + `tar`), and generates the external repository's BUILD.bazel from
code. No package manager and no runtime download occurs.

Consumers wire this into MODULE.bazel:

       playwright_browser = use_extension(
           "//third_party/playwright-browser:playwright-browser-module-extension.bzl",
           "playwright_browser",
       )
       playwright_browser.archive(name = "playwright_browser")
       use_repo(playwright_browser, "playwright_browser")
"""

_PIN = Label("//third_party/playwright-browser:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_WHITESPACE = " \t\r\n"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/playwright-browser/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/playwright-browser/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _check_sha(field, value):
    if len(value) != 64 or not _is_lower_hex(value):
        fail("third_party/playwright-browser/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_relative(field, value):
    if type(value) != "string" or value == "":
        fail("third_party/playwright-browser/pin.json: %s must be a non-empty string" % field)
    if value.startswith("/") or "\\" in value:
        fail("third_party/playwright-browser/pin.json: %s %r must be a relative POSIX path" % (field, value))
    for part in value.split("/"):
        if part == ".." or part == "" or part == ".":
            fail("third_party/playwright-browser/pin.json: %s %r has an invalid path component" % (field, value))

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in [
        "name",
        "version",
        "revision",
        "upstream",
        "sha256",
        "owner_repo",
        "asset",
        "binary_sha256",
        "strip_prefix",
    ]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/playwright-browser/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])
    _check_relative("strip_prefix", pin["strip_prefix"])

    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail(
            "third_party/playwright-browser/pin.json: asset %r does not match upstream basename %r" % (
                pin["asset"],
                _upstream_basename(pin["upstream"]),
            ),
        )

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/playwright-browser/pin.json: files must be a non-empty list")

    seen_dests = {}
    for entry in files:
        if type(entry) != "dict":
            fail("third_party/playwright-browser/pin.json: files entries must be objects")
        for field in ["package", "version", "url", "sha256", "dest"]:
            _require(entry, field)
        if not entry["url"].startswith("https://"):
            fail("third_party/playwright-browser/pin.json: files[].url %r is not https" % entry["url"])
        _check_sha("files[].sha256", entry["sha256"])
        _check_relative("files[].dest", entry["dest"])
        if entry["dest"] in seen_dests:
            fail("third_party/playwright-browser/pin.json: duplicate files[].dest %r" % entry["dest"])
        seen_dests[entry["dest"]] = True

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "browser",
    srcs = glob(
        ["browser/**"],
        exclude = [
            "browser/chrome-headless-shell-linux-arm64/chrome-headless-shell",
            "browser/chrome-headless-shell-linux-arm64/libEGL.so",
            "browser/chrome-headless-shell-linux-arm64/libGLESv2.so",
            "browser/chrome-headless-shell-linux-arm64/libvk_swiftshader.so",
            "browser/chrome-headless-shell-linux-arm64/libvulkan.so.1",
        ],
        allow_empty = False,
    ),
)

filegroup(
    name = "browser_executables",
    srcs = [
        "browser/chrome-headless-shell-linux-arm64/chrome-headless-shell",
        "browser/chrome-headless-shell-linux-arm64/libEGL.so",
        "browser/chrome-headless-shell-linux-arm64/libGLESv2.so",
        "browser/chrome-headless-shell-linux-arm64/libvk_swiftshader.so",
        "browser/chrome-headless-shell-linux-arm64/libvulkan.so.1",
    ],
)

filegroup(
    name = "libraries",
    srcs = glob(
        [
            "lib/aarch64-linux-gnu/**",
            "usr/lib/aarch64-linux-gnu/**",
            "usr/share/fonts/**",
            "etc/fonts/**",
        ],
        exclude = ["usr/lib/aarch64-linux-gnu/glib-2.0/**"],
        allow_empty = False,
    ),
)
"""

def _first_token(value):
    for index, character in enumerate(value.elems()):
        if character in _WHITESPACE:
            return value[:index]
    return value

def _sha256_of(ctx, path):
    if not ctx.path(path).exists:
        fail(
            "third_party/playwright-browser: expected extracted binary %r does not exist; " % path +
            "check pin.json strip_prefix and the archive contents",
        )
    for command in (["sha256sum", path], ["shasum", "-a", "256", path]):
        result = ctx.execute(command)
        if result.return_code != 0:
            continue
        output = result.stdout.strip()
        if output == "":
            fail("third_party/playwright-browser: hashing tool produced no output for %r" % path)
        digest = _first_token(output)
        if len(digest) != 64 or not _is_lower_hex(digest):
            fail("third_party/playwright-browser: hashing tool returned malformed digest %r for %r" % (digest, path))
        return digest
    fail("third_party/playwright-browser: unable to compute sha256 of %r" % path)

def _extract_deb(ctx, deb, label):
    dpkg_deb = ctx.which("dpkg-deb")
    if dpkg_deb != None:
        result = ctx.execute([dpkg_deb, "-x", deb, "."])
        if result.return_code != 0:
            fail("third_party/playwright-browser: dpkg-deb -x %s failed: %s" % (label, result.stderr))
        return

    for tool in ["ar", "tar", "sh"]:
        if ctx.which(tool) == None:
            fail(
                "third_party/playwright-browser: extracting %s needs dpkg-deb or, " % label +
                "as a fallback, the host tools ar, tar, and sh; %r is missing" % tool,
            )
    result = ctx.execute([
        "sh",
        "-c",
        'set -e; member="$(ar t "$1" | grep "^data\\.tar")"; ar p "$1" "$member" | tar -x -C "$2"',
        "_",
        deb,
        ".",
    ])
    if result.return_code != 0:
        fail("third_party/playwright-browser: extracting %s failed: %s" % (label, result.stderr))

def _playwright_browser_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        output = "browser",
    )

    binary = "browser/%s/chrome-headless-shell" % pin["strip_prefix"]
    actual_sha256 = _sha256_of(ctx, binary)
    if actual_sha256 != pin["binary_sha256"]:
        fail(
            "third_party/playwright-browser: binary_sha256 mismatch for %r: expected %s, got %s" % (
                binary,
                pin["binary_sha256"],
                actual_sha256,
            ),
        )

    for entry in pin["files"]:
        ctx.download(
            url = entry["url"],
            sha256 = entry["sha256"],
            output = entry["dest"],
        )
        _extract_deb(ctx, entry["dest"], entry["package"])

    ctx.file("BUILD.bazel", _render_build_file())

_playwright_browser_archive = repository_rule(
    implementation = _playwright_browser_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads and unpacks the pinned Playwright browser archive and Debian runtime packages.",
)

def _playwright_browser_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _playwright_browser_archive(
                name = tag.name,
                pin = tag.pin,
            )

playwright_browser = module_extension(
    implementation = _playwright_browser_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
