"""Module extension for the minimal glibc userland used by the opencode image.

The pinned OpenCode release asset is a glibc executable
(`PT_INTERP=/lib/ld-linux-aarch64.so.1`), but the image rootfs is scratch and
ships no dynamic loader or C++ runtime. This repository downloads the pinned
Debian bookworm arm64 packages that supply exactly that userland:

    libc6        -> ld-linux-aarch64.so.1, libc.so.6, libm.so.6,
                    libpthread.so.0, libdl.so.2
    libstdc++6   -> libstdc++.so.6 (GLIBCXX_3.4.21+)
    libgcc-s1    -> libgcc_s.so.1

Each `.deb` is integrity-checked by `ctx.download` from `pin.json`, then
unpacked with `dpkg-deb -x`, falling back to `ar` + `tar` when `dpkg-deb` is
not on the host. The generated BUILD exposes the extracted files directly
(`//:lib/...`, `//:usr/lib/...`), so the image tar can map each file to its
final destination explicitly.
"""

_PIN = Label("//third_party/glibc-userland:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/glibc-userland/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/glibc-userland/pin.json: field %r must be a string" % field)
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
        fail("third_party/glibc-userland/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_dest(dest):
    if type(dest) != "string" or dest == "":
        fail("third_party/glibc-userland/pin.json: files[].dest must be a non-empty string")
    if dest.startswith("/") or "\\" in dest:
        fail("third_party/glibc-userland/pin.json: files[].dest %r must be a relative POSIX path" % dest)
    for part in dest.split("/"):
        if part == "..":
            fail("third_party/glibc-userland/pin.json: files[].dest %r must not contain '..'" % dest)

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/glibc-userland/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/glibc-userland/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/glibc-userland/pin.json: files must be a non-empty list")

    for entry in files:
        if type(entry) != "dict":
            fail("third_party/glibc-userland/pin.json: files entries must be objects")
        url = entry.get("url", "")
        sha256 = entry.get("sha256", "")
        if not url.startswith("https://"):
            fail("third_party/glibc-userland/pin.json: files[].url %r is not https" % url)
        _check_sha("files[].sha256", sha256)
        _check_dest(entry.get("dest", ""))

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

# Concrete file targets (//:lib/..., //:usr/lib/...) are the supported
# boundary: the image tar maps each one to its final path explicitly.
exports_files(glob(["lib/**", "usr/lib/**"]))

filegroup(
    name = "runtime",
    srcs = glob(["lib/**", "usr/lib/**"]),
)
"""

def _extract_deb(ctx, deb, label):
    dpkg_deb = ctx.which("dpkg-deb")
    if dpkg_deb != None:
        result = ctx.execute([dpkg_deb, "-x", deb, "."])
        if result.return_code != 0:
            fail("third_party/glibc-userland: dpkg-deb -x %s failed: %s" % (deb, result.stderr))
        return

    # Fallback: a .deb is an ar archive whose data member is a compressed tar.
    # `ar p` streams that member and GNU tar auto-detects its compression.
    # Starlark cannot decode the ar container or the xz payload, so this path
    # depends on the host's ar and tar. Fail early with an actionable message
    # rather than a cryptic shell error.
    for tool in ["ar", "tar", "sh"]:
        if ctx.which(tool) == None:
            fail(
                "third_party/glibc-userland: extracting %s needs dpkg-deb or, " +
                "as a fallback, the host tools ar, tar, and sh; %r is missing" % (deb, tool),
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
        fail("third_party/glibc-userland: extracting %s failed: %s" % (deb, result.stderr))

def _glibc_userland_impl(ctx):
    pin = _parse_pin(ctx)

    for i in range(len(pin["files"])):
        entry = pin["files"][i]
        ctx.download(
            url = pin["files"][i]["url"],
            sha256 = pin["files"][i]["sha256"],
            output = entry["dest"],
        )
        _extract_deb(ctx, entry["dest"], pin["files"][i]["sha256"])

    ctx.file("BUILD.bazel", _render_build_file())

_glibc_userland_archive = repository_rule(
    implementation = _glibc_userland_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads and unpacks the pinned glibc/libstdc++/libgcc Debian packages.",
)

def _glibc_userland_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _glibc_userland_archive(
                name = tag.name,
                pin = tag.pin,
            )

glibc_userland = module_extension(
    implementation = _glibc_userland_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
