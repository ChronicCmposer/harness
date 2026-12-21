"""Module extension for the pinned glibc locale sources and localedef binary.

pin.json is the single source of truth for the Debian bookworm packages used to
generate the en_US.UTF-8 locale archive: the locales source package and the
matching libc-bin package containing localedef. The extension downloads each
package, verifies its SHA-256, unpacks it, and generates a BUILD exposing the
locale sources, UTF-8 charmap, and localedef binary.
"""

_PIN = Label("//third_party/locale:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/locale/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/locale/pin.json: field %r must be a string" % field)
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
        fail("third_party/locale/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_dest(dest):
    if type(dest) != "string" or dest == "":
        fail("third_party/locale/pin.json: files[].dest must be a non-empty string")
    if dest.startswith("/") or "\\" in dest:
        fail("third_party/locale/pin.json: files[].dest %r must be a relative POSIX path" % dest)
    for part in dest.split("/"):
        if part == "..":
            fail("third_party/locale/pin.json: files[].dest %r must not contain '..'" % dest)

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/locale/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/locale/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/locale/pin.json: files must be a non-empty list")

    for entry in files:
        if type(entry) != "dict":
            fail("third_party/locale/pin.json: files entries must be objects")
        url = entry.get("url", "")
        sha256 = entry.get("sha256", "")
        if not url.startswith("https://"):
            fail("third_party/locale/pin.json: files[].url %r is not https" % url)
        _check_sha("files[].sha256", sha256)
        _check_dest(entry.get("dest", ""))

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

exports_files(glob([
    "usr/bin/localedef",
    "usr/share/i18n/locales/*",
    "usr/share/i18n/charmaps/UTF-8.gz",
]))

filegroup(
    name = "localedef",
    srcs = ["usr/bin/localedef"],
)

filegroup(
    name = "locale_sources",
    srcs = glob(["usr/share/i18n/locales/*"]),
)

filegroup(
    name = "charmap",
    srcs = ["usr/share/i18n/charmaps/UTF-8.gz"],
)
"""

def _extract_deb(ctx, deb):
    dpkg_deb = ctx.which("dpkg-deb")
    if dpkg_deb == None:
        fail("third_party/locale: extracting %s needs dpkg-deb on PATH" % deb)
    result = ctx.execute([dpkg_deb, "-x", deb, "."])
    if result.return_code != 0:
        fail("third_party/locale: dpkg-deb -x %s failed: %s" % (deb, result.stderr))

def _locale_impl(ctx):
    pin = _parse_pin(ctx)

    for entry in pin["files"]:
        ctx.download(
            url = entry["url"],
            sha256 = entry["sha256"],
            output = entry["dest"],
        )
        _extract_deb(ctx, entry["dest"])

    ctx.file("BUILD.bazel", _render_build_file())

_locale_archive = repository_rule(
    implementation = _locale_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads and unpacks the pinned Debian locales and libc-bin packages.",
)

def _locale_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _locale_archive(
                name = tag.name,
                pin = tag.pin,
            )

locale = module_extension(
    implementation = _locale_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
