"""Module extension for the linux/arm64 slice of onnxruntime-node.

The published `onnxruntime-node` npm tarball is ~288 MiB because it carries
every platform slice. This repository downloads the pinned tarball, verifies
its SHA-256, and keeps only what the linux/arm64 runtime needs:

    onnxruntime-node/package.json
    onnxruntime-node/dist/**            (CommonJS loader)
    onnxruntime-node/lib/**             (TypeScript sources)
    onnxruntime-node/bin/napi-v6/linux/arm64/onnxruntime_binding.node
    onnxruntime-node/bin/napi-v6/linux/arm64/libonnxruntime.so.1

It also unpacks the exact `onnxruntime-common@1.30.0` that the node package
requires. Both live under `node_modules/` in the plugin tree; the extension's
output is a single filegroup over the pruned tree.

`onnxruntime-node` is a Node-API v6 addon; Bun >= 1.4.0 loads it in-process on
glibc (verified in the accompanying report).
"""

_PIN = Label("//third_party/onnxruntime-node:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/onnxruntime-node/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/onnxruntime-node/pin.json: field %r must be a string" % field)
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
        fail("third_party/onnxruntime-node/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_dest(dest):
    if type(dest) != "string" or dest == "":
        fail("third_party/onnxruntime-node/pin.json: files[].dest must be a non-empty string")
    if dest.startswith("/") or "\\" in dest:
        fail("third_party/onnxruntime-node/pin.json: files[].dest %r must be a relative POSIX path" % dest)
    for part in dest.split("/"):
        if part == "..":
            fail("third_party/onnxruntime-node/pin.json: files[].dest %r must not contain '..'" % dest)

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/onnxruntime-node/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/onnxruntime-node/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/onnxruntime-node/pin.json: files must be a non-empty list")

    for entry in files:
        if type(entry) != "dict":
            fail("third_party/onnxruntime-node/pin.json: files entries must be objects")
        url = entry.get("url", "")
        if not url.startswith("https://"):
            fail("third_party/onnxruntime-node/pin.json: files[].url %r is not https" % url)
        _check_sha("files[].sha256", entry.get("sha256", ""))
        _check_dest(entry.get("dest", ""))
        if entry.get("layout") not in ["node-slice", "package"]:
            fail("third_party/onnxruntime-node/pin.json: files[].layout must be 'node-slice' or 'package'")

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "onnxruntime",
    srcs = glob(
        ["onnxruntime-node/**", "onnxruntime-common/**"],
        exclude = ["*.tgz"],
    ),
)
"""

def _run(ctx, argv, description):
    result = ctx.execute(argv)
    if result.return_code != 0:
        fail("third_party/onnxruntime-node: %s failed: %s" % (description, result.stderr))

def _extract_node_slice(ctx, archive, output):
    _run(ctx, ["mkdir", "-p", output], "mkdir -p %s" % output)
    _run(
        ctx,
        [
            "tar",
            "xzf",
            archive,
            "-C",
            output,
            "--strip-components=1",
            "--wildcards",
            "package/package.json",
            "package/dist/*",
            "package/lib/*",
            "package/bin/napi-v6/linux/arm64/*",
        ],
        "extracting the linux/arm64 slice of %s" % archive,
    )

def _extract_package(ctx, archive, output):
    _run(ctx, ["mkdir", "-p", output], "mkdir -p %s" % output)
    _run(ctx, ["tar", "xzf", archive, "-C", output, "--strip-components=1"], "extracting %s" % archive)

def _onnxruntime_node_impl(ctx):
    pin = _parse_pin(ctx)

    if ctx.which("tar") == None:
        fail(
            "third_party/onnxruntime-node: pruning the npm tarballs needs the " +
            "host `tar` tool; it was not found on PATH",
        )

    for i in range(len(pin["files"])):
        entry = pin["files"][i]
        ctx.download(
            url = pin["files"][i]["url"],
            sha256 = pin["files"][i]["sha256"],
            output = entry["dest"],
        )
        if entry["layout"] == "node-slice":
            _extract_node_slice(ctx, entry["dest"], "onnxruntime-node")
        else:
            _extract_package(ctx, entry["dest"], "onnxruntime-common")

    ctx.file("BUILD.bazel", _render_build_file())

_onnxruntime_node_archive = repository_rule(
    implementation = _onnxruntime_node_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads onnxruntime-node + onnxruntime-common and keeps the linux/arm64 slice.",
)

def _onnxruntime_node_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _onnxruntime_node_archive(
                name = tag.name,
                pin = tag.pin,
            )

onnxruntime_node = module_extension(
    implementation = _onnxruntime_node_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
