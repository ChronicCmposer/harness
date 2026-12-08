"""Module extension for the vendored opencode-magic-context npm package.

This is a **vendor-don't-build** package. The published npm tarball contains
both the v1 `dist/` tree and the OpenCode-2 `dist/v2/` tree, `src/`,
`index.js`, `tui.js`, and `package.json`. Nothing is bundled or recompiled
here.

The extension ships the **OpenCode-2 lane only**:

1. extracts the pinned npm tarball verbatim;
2. prunes everything except `dist/v2/`, `package.json`, `README.md`, and the
   runtime closure: v1 `dist/` children, `src/`, `index.js`, `tui.js`, and the
   type-only `.d.ts`/`.d.ts.map` files are deleted;
3. rewrites `package.json` so `main`/`exports["."]` point at
   `dist/v2/server.js`, removes the `./tui` export, and reduces `oc-plugin` to
   `["server"]`;
4. applies the data-driven P1/P2/P3 patches from `pin.json` to the v2
   transformer files;
5. extracts the complete pinned runtime dependency closure into
   `node_modules/` (URL + sha256 per package);
6. writes the vendored LICENSE/NOTICE and generates the external BUILD file.

A missing or duplicated patch anchor fails the repository rule instead of
silently shipping an unpatched or partially staged tree. Every download is a
fixed URL verified by Bazel against a pinned sha256; no package manager runs.
"""

_PIN = Label("//third_party/opencode-magic-context:pin.json")
_HEX_DIGITS = "0123456789abcdef"
_TGZ_DIR = "_pkgs"

_PATCH_IDS = ["P1", "P2", "P3"]
_RUNTIME_MODES = ["full", "members"]

# Fields that belonged to the removed Bun-rebuild design. Their presence would
# mean a stale pin is still driving the old build path.
_LEGACY_FIELDS = ["artifact_kind", "bun_toolchain", "entry_points", "externals"]


def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/opencode-magic-context/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/opencode-magic-context/pin.json: field %r must be a string" % field)
    return value


def _require_dict(value, field):
    if type(value) != "dict":
        fail("third_party/opencode-magic-context/pin.json: %r must be an object" % field)
    return value


def _string_list(value, field, allow_empty = False):
    if type(value) != "list":
        fail("third_party/opencode-magic-context/pin.json: %r must be a list" % field)
    if not allow_empty and len(value) == 0:
        fail("third_party/opencode-magic-context/pin.json: %r must be non-empty" % field)
    for item in value:
        if type(item) != "string" or item == "":
            fail("third_party/opencode-magic-context/pin.json: %r entries must be non-empty strings" % field)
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
        fail("third_party/opencode-magic-context/pin.json: %s %r is not 64 lowercase hex digits" % (field, value))


def _check_rel(path, value, field):
    if type(value) != "string" or value == "":
        fail("third_party/opencode-magic-context/pin.json: %s must be a non-empty string" % field)
    if value.startswith("/") or "\\" in value:
        fail("third_party/opencode-magic-context/pin.json: %s %r must be a relative POSIX path" % (field, value))
    for part in value.split("/"):
        if part == "..":
            fail("third_party/opencode-magic-context/pin.json: %s %r must not contain '..'" % (field, value))


def _parse_shipping(pin):
    shipping = _require_dict(pin.get("shipping"), "shipping")

    lane = _require(shipping, "lane")
    entry = _require(shipping, "server_entry")
    _check_rel("shipping.lane", lane, "shipping.lane")
    _check_rel("shipping.server_entry", entry, "shipping.server_entry")
    if not lane.startswith("dist/") or lane == "dist/":
        fail("third_party/opencode-magic-context/pin.json: shipping.lane %r must be a dist/ subtree" % lane)
    if not entry.startswith(lane + "/"):
        fail("third_party/opencode-magic-context/pin.json: shipping.server_entry %r must live under %r" % (entry, lane))

    _string_list(shipping.get("remove_paths", []), "shipping.remove_paths", allow_empty = True)
    _string_list(shipping.get("remove_suffixes", []), "shipping.remove_suffixes", allow_empty = True)

    pkg = _require_dict(shipping.get("package"), "shipping.package")
    main = _require(pkg, "main")
    if main != entry:
        fail("third_party/opencode-magic-context/pin.json: shipping.package.main %r must equal server_entry %r" % (main, entry))
    exports = _require_dict(pkg.get("exports"), "shipping.package.exports")
    root = _require_dict(exports.get("."), 'shipping.package.exports["."]')
    imported = _require(root, "import")
    if imported != "./" + entry:
        fail("third_party/opencode-magic-context/pin.json: shipping.package.exports[\".\"].import %r must be './%s'" % (imported, entry))
    for subpath in exports.keys():
        if subpath != ".":
            fail("third_party/opencode-magic-context/pin.json: shipping.package.exports must only expose %r, got %r" % (".", subpath))
    if _string_list(pkg.get("oc_plugin"), "shipping.package.oc_plugin") != ["server"]:
        fail("third_party/opencode-magic-context/pin.json: shipping.package.oc_plugin must be exactly [\"server\"]")
    _string_list(pkg.get("remove_fields", []), "shipping.package.remove_fields", allow_empty = True)
    _string_list(pkg.get("files", []), "shipping.package.files")

    return shipping


def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset"]:
        _require(pin, field)
    if not pin["upstream"].startswith("https://"):
        fail("third_party/opencode-magic-context/pin.json: upstream %r is not https" % pin["upstream"])
    if pin.get("source_only") != True:
        fail("third_party/opencode-magic-context/pin.json: source_only must be true")
    for field in _LEGACY_FIELDS:
        if field in pin:
            fail("third_party/opencode-magic-context/pin.json: legacy Bun-build field %r must be removed" % field)
    _check_sha("sha256", pin["sha256"])
    _check_rel("strip_prefix", pin.get("strip_prefix", ""), "strip_prefix")
    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/opencode-magic-context/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    shipping = _parse_shipping(pin)

    runtime = pin.get("runtime_packages")
    if type(runtime) != "list" or len(runtime) == 0:
        fail("third_party/opencode-magic-context/pin.json: runtime_packages must be a non-empty list")
    seen_names = {}
    seen_dests = {}
    for entry in runtime:
        _require(entry, "name")
        _require(entry, "url")
        _require(entry, "sha256")
        _require(entry, "dest")
        if not entry["url"].startswith("https://"):
            fail("third_party/opencode-magic-context/pin.json: runtime package %r url is not https" % entry["name"])
        _check_sha("runtime sha256", entry["sha256"])
        _check_rel("dest", entry["dest"], "dest")
        if entry["name"] in seen_names:
            fail("third_party/opencode-magic-context/pin.json: duplicate runtime package %r" % entry["name"])
        seen_names[entry["name"]] = True
        if entry["dest"] in seen_dests:
            fail("third_party/opencode-magic-context/pin.json: duplicate runtime dest %r" % entry["dest"])
        seen_dests[entry["dest"]] = True
        if entry.get("mode") not in _RUNTIME_MODES:
            fail("third_party/opencode-magic-context/pin.json: runtime package %r mode must be one of %r" % (entry["name"], _RUNTIME_MODES))
        if entry["mode"] == "members":
            members = entry.get("members")
            if type(members) != "list" or len(members) == 0:
                fail("third_party/opencode-magic-context/pin.json: runtime package %r must list members" % entry["name"])

    patches = pin.get("patches")
    if type(patches) != "list" or len(patches) == 0:
        fail("third_party/opencode-magic-context/pin.json: patches must be a non-empty list")
    seen_patches = {}
    lane = shipping["lane"]
    for patch in patches:
        if patch.get("id") not in _PATCH_IDS:
            fail("third_party/opencode-magic-context/pin.json: patch id %r is not one of %r" % (patch.get("id"), _PATCH_IDS))
        _check_rel("patch target", patch.get("target", ""), "patch target")
        if not patch["target"].startswith(lane + "/"):
            fail("third_party/opencode-magic-context/pin.json: patch %r target %r must live under the shipped lane %r" % (patch["id"], patch["target"], lane))
        for field in ["find", "replace"]:
            if type(patch.get(field)) != "string" or patch[field] == "":
                fail("third_party/opencode-magic-context/pin.json: patch %r %s must be a non-empty string" % (patch["id"], field))
        seen_patches[patch["id"]] = True
    for required in _PATCH_IDS:
        if required not in seen_patches:
            fail("third_party/opencode-magic-context/pin.json: patches must include %s" % required)

    return pin


def _patch(ctx, target, old, new, label):
    if not ctx.path(target).exists:
        fail("third_party/opencode-magic-context: patch %s target %r does not exist" % (label, target))
    content = ctx.read(target)
    count = content.count(old)
    if count != 1:
        fail("third_party/opencode-magic-context: patch %s expected exactly one anchor in %s, found %d" % (label, target, count))
    ctx.file(target, content.replace(old, new))


def _delete_if_present(ctx, path):
    if ctx.path(path).exists:
        ctx.delete(path)


def _prune_to_lane(ctx, shipping):
    for relative in shipping.get("remove_paths", []):
        _delete_if_present(ctx, relative)

    lane = shipping["lane"].split("/")
    if len(lane) != 2 or lane[0] != "dist":
        fail("third_party/opencode-magic-context: shipping.lane %r must have the form dist/<lane>" % shipping["lane"])
    if not ctx.path("dist").exists:
        fail("third_party/opencode-magic-context: extracted tarball has no dist/ directory")
    for child in ctx.path("dist").readdir():
        if child.basename != lane[1]:
            ctx.delete(child)

    suffixes = shipping.get("remove_suffixes", [])
    if suffixes:
        args = ["find", shipping["lane"], "-type", "f", "("]
        for index, suffix in enumerate(suffixes):
            if index > 0:
                args.append("-o")
            args.extend(["-name", "*" + suffix])
        args.extend([")", "-delete"])
        result = ctx.execute(args)
        if result.return_code != 0:
            fail("third_party/opencode-magic-context: pruning type-only files failed: %s" % result.stderr)
        result = ctx.execute(["find", shipping["lane"], "-type", "d", "-empty", "-delete"])
        if result.return_code != 0:
            fail("third_party/opencode-magic-context: pruning empty directories failed: %s" % result.stderr)


def _rewrite_package_json(ctx, shipping):
    package = json.decode(ctx.read("package.json"))
    adjustment = shipping["package"]
    package["main"] = adjustment["main"]
    package["exports"] = adjustment["exports"]
    package["oc-plugin"] = adjustment["oc_plugin"]
    package["files"] = adjustment["files"]
    for field in adjustment.get("remove_fields", []):
        package.pop(field, None)
    ctx.file("package.json", json.encode(package))


def _file_name(entry):
    return entry["url"].split("#")[0].split("?")[0].split("/")[-1]


def _extract_members(ctx, tgz, dest, members, name):
    result = ctx.execute(["mkdir", "-p", dest])
    if result.return_code != 0:
        fail("third_party/opencode-magic-context: mkdir %r failed: %s" % (dest, result.stderr))
    result = ctx.execute(["tar", "-xzf", tgz, "--strip-components=1", "-C", dest] + members)
    if result.return_code != 0:
        fail("third_party/opencode-magic-context: extracting members for %r failed: %s" % (name, result.stderr))


def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

# The v2-only vendored tree: dist/v2/ (OpenCode-2 server lane), the adjusted
# package.json, README.md, LICENSE/NOTICE, and the complete pinned runtime
# node_modules closure. v1 dist/, src/, tui.js, and type-only declarations are
# pruned during staging. `_pkgs/` holds the transient tarballs.
filegroup(
    name = "tree",
    srcs = glob(
        ["**"],
        exclude = ["BUILD.bazel", "REPO.bazel", "_pkgs/**"],
    ),
)

filegroup(
    name = "package_json",
    srcs = ["package.json"],
)

exports_files(["package.json"])
"""


def _opencode_magic_context_impl(ctx):
    pin = _parse_pin(ctx)
    shipping = pin["shipping"]

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )

    _prune_to_lane(ctx, shipping)

    for patch in pin["patches"]:
        _patch(ctx, patch["target"], patch["find"], patch["replace"], patch["id"])

    _rewrite_package_json(ctx, shipping)

    for entry in pin["runtime_packages"]:
        if entry["mode"] == "full":
            ctx.download_and_extract(
                url = entry["url"],
                sha256 = entry["sha256"],
                stripPrefix = "package",
                output = entry["dest"],
            )
        else:
            tgz = _TGZ_DIR + "/" + _file_name(entry)
            ctx.download(
                url = entry["url"],
                sha256 = entry["sha256"],
                output = tgz,
            )
            _extract_members(ctx, tgz, entry["dest"], entry["members"], entry["name"])

    ctx.template("LICENSE", ctx.attr.license)
    ctx.template("NOTICE", ctx.attr.notice)

    ctx.file("BUILD.bazel", _render_build_file())


_opencode_magic_context_archive = repository_rule(
    implementation = _opencode_magic_context_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "license": attr.label(
            default = Label("//third_party/opencode-magic-context:LICENSE"),
            allow_single_file = True,
        ),
        "notice": attr.label(
            default = Label("//third_party/opencode-magic-context:NOTICE"),
            allow_single_file = True,
        ),
    },
    doc = "Fetches the pinned plugin source + runtime tarballs, prunes to the v2 lane, patches, and assembles node_modules.",
)


def _opencode_magic_context_impl_extension(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _opencode_magic_context_archive(
                name = tag.name,
                pin = tag.pin,
            )


opencode_magic_context = module_extension(
    implementation = _opencode_magic_context_impl_extension,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
