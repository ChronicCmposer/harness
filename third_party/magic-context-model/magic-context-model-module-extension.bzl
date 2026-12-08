"""Module extension for the q8 `Xenova/all-MiniLM-L6-v2` ONNX model.

The plugin's default local embedding model is `Xenova/all-MiniLM-L6-v2`. This
bundle pins an immutable Hugging Face commit and ships only the four files the
transformers.js `feature-extraction` pipeline reads for `dtype: "q8"`:

    config.json
    tokenizer.json
    tokenizer_config.json
    onnx/model_quantized.onnx      (22,972,370 B, q8)

Each file is downloaded individually into its nested path and verified against
its own SHA-256 from `pin.json`; there is no archive flattening. The generated
BUILD exposes the tree so the image tar can map each file explicitly.
"""

_PIN = Label("//third_party/magic-context-model:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/magic-context-model/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/magic-context-model/pin.json: field %r must be a string" % field)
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
        fail("third_party/magic-context-model/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_path(path):
    if type(path) != "string" or path == "":
        fail("third_party/magic-context-model/pin.json: files[].path must be a non-empty string")
    if path.startswith("/") or "\\" in path:
        fail("third_party/magic-context-model/pin.json: files[].path %r must be a relative POSIX path" % path)
    for part in path.split("/"):
        if part == "..":
            fail("third_party/magic-context-model/pin.json: files[].path %r must not contain '..'" % path)

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/magic-context-model/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/magic-context-model/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/magic-context-model/pin.json: files must be a non-empty list")

    for entry in files:
        if type(entry) != "dict":
            fail("third_party/magic-context-model/pin.json: files entries must be objects")
        url = entry.get("url", "")
        if not url.startswith("https://"):
            fail("third_party/magic-context-model/pin.json: files[].url %r is not https" % url)
        _check_sha("files[].sha256", entry.get("sha256", ""))
        _check_path(entry.get("path", ""))

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "model",
    srcs = glob(["Xenova/**"]),
)
"""

def _magic_context_model_impl(ctx):
    pin = _parse_pin(ctx)

    for i in range(len(pin["files"])):
        ctx.download(
            url = pin["files"][i]["url"],
            sha256 = pin["files"][i]["sha256"],
            output = pin["files"][i]["path"],
        )

    ctx.file("BUILD.bazel", _render_build_file())

_magic_context_model_archive = repository_rule(
    implementation = _magic_context_model_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads the pinned q8 all-MiniLM-L6-v2 ONNX model files.",
)

def _magic_context_model_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _magic_context_model_archive(
                name = tag.name,
                pin = tag.pin,
            )

magic_context_model = module_extension(
    implementation = _magic_context_model_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
