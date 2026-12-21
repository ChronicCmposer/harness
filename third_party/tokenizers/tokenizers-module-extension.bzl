_PIN = Label("//third_party/tokenizers:pin.json")
_HEX_DIGITS = "0123456789abcdef"

def _require(value_map, field):
    value = value_map.get(field)
    if value == None or value == "":
        fail("third_party/tokenizers/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/tokenizers/pin.json: field %r must be a string" % field)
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
        fail("third_party/tokenizers/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))

def _check_commit(field, value):
    if len(value) != 40 or not _is_lower_hex(value):
        fail("third_party/tokenizers/pin.json: %s %r is not a 40-character lowercase hex commit" % (field, value))

def _check_path(path_value):
    if type(path_value) != "string" or path_value == "":
        fail("third_party/tokenizers/pin.json: files[].path must be a non-empty string")
    if path_value.startswith("/") or "\\" in path_value:
        fail("third_party/tokenizers/pin.json: files[].path %r must be a relative POSIX path" % path_value)
    for part in path_value.split("/"):
        if part == "..":
            fail("third_party/tokenizers/pin.json: files[].path %r must not contain '..'" % path_value)

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "binary_sha256"]:
        _require(pin, field)

    if not pin["upstream"].startswith("https://"):
        fail("third_party/tokenizers/pin.json: upstream %r is not https" % pin["upstream"])

    _check_sha("sha256", pin["sha256"])
    _check_sha("binary_sha256", pin["binary_sha256"])

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/tokenizers/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    files = pin.get("files")
    if type(files) != "list" or len(files) == 0:
        fail("third_party/tokenizers/pin.json: files must be a non-empty list")

    seen_paths = {}
    for entry in files:
        if type(entry) != "dict":
            fail("third_party/tokenizers/pin.json: files entries must be objects")
        repo = _require(entry, "repo")
        commit = _require(entry, "commit")
        _check_commit("files[].commit", commit)
        url = _require(entry, "url")
        expected_prefix = "https://huggingface.co/%s/resolve/%s/" % (repo, commit)
        if not url.startswith(expected_prefix):
            fail("third_party/tokenizers/pin.json: files[].url %r must start with %r" % (url, expected_prefix))
        _check_sha("files[].sha256", entry.get("sha256", ""))
        path_value = entry.get("path", "")
        _check_path(path_value)
        if path_value in seen_paths:
            fail("third_party/tokenizers/pin.json: duplicate files[].path %r" % path_value)
        seen_paths[path_value] = True
        size = entry.get("bytes")
        if type(size) != "int" or size <= 0:
            fail("third_party/tokenizers/pin.json: files[].bytes must be a positive integer")

    return pin

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "deepseek_tokenizer_json",
    srcs = ["deepseek-ai/DeepSeek-V4.1-Flash/tokenizer.json"],
)

filegroup(
    name = "deepseek_chat_template_jinja",
    srcs = ["deepseek-ai/DeepSeek-V4.1-Flash/chat_template.jinja"],
)

filegroup(
    name = "minicpm_tokenizer_json",
    srcs = ["openbmb/MiniCPM5-2B/tokenizer.json"],
)

filegroup(
    name = "minicpm_chat_template_jinja",
    srcs = ["openbmb/MiniCPM5-2B/chat_template.jinja"],
)

filegroup(
    name = "deepseek_assets",
    srcs = [
        ":deepseek_tokenizer_json",
        ":deepseek_chat_template_jinja",
    ],
)

filegroup(
    name = "minicpm_assets",
    srcs = [
        ":minicpm_tokenizer_json",
        ":minicpm_chat_template_jinja",
    ],
)

filegroup(
    name = "assets",
    srcs = [
        ":deepseek_assets",
        ":minicpm_assets",
    ],
)
"""

def _tokenizers_impl(ctx):
    pin = _parse_pin(ctx)

    for entry in pin["files"]:
        ctx.download(
            url = entry["url"],
            sha256 = entry["sha256"],
            output = entry["path"],
        )

    ctx.file("BUILD.bazel", _render_build_file())

_tokenizers_archive = repository_rule(
    implementation = _tokenizers_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    doc = "Downloads the four pinned tokenizer and chat-template assets.",
)

def _tokenizers_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _tokenizers_archive(
                name = tag.name,
                pin = tag.pin,
            )

tokenizers = module_extension(
    implementation = _tokenizers_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
