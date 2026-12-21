_PIN = Label("//third_party/opencode/source_build:pin.json")
_MANIFEST = Label("//third_party/opencode/source_build:npm.lock.json")
_OVERLAY = Label("//third_party/opencode/source_build:overlay")
_HEX_DIGITS = "0123456789abcdef"
_BASE64_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/="
_TARBALL_DIR = "npm-tarballs"

def _require(mapping, field, context):
    if type(mapping) != "dict":
        fail("%s must be an object" % context)
    value = mapping.get(field)
    if value == None or value == "":
        fail("%s: missing required field %r" % (context, field))
    if type(value) != "string":
        fail("%s: field %r must be a string" % (context, field))
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _upstream_basename(upstream):
    for separator in ["?", "#"]:
        index = upstream.find(separator)
        if index >= 0:
            upstream = upstream[:index]
    return upstream.split("/")[-1]

def _check_relative_path(context, field, value):
    if type(value) != "string" or value == "":
        fail("%s: %s must be a non-empty relative POSIX path" % (context, field))
    if value.startswith("/") or "\\" in value:
        fail("%s: %s %r must be a relative POSIX path" % (context, field, value))
    for part in value.split("/"):
        if part == "" or part == "." or part == "..":
            fail("%s: %s %r must not contain empty, '.' or '..' components" % (context, field, value))

def _check_integrity(context, value):
    if type(value) != "string" or value == "":
        fail("%s: integrity must be a non-empty string" % context)
    index = value.find("-")
    if index <= 0 or index == len(value) - 1:
        fail("%s: malformed integrity %r" % (context, value))
    algorithm = value[:index]
    encoded = value[index + 1:]
    expected = 0
    if algorithm == "sha512":
        expected = 88
    elif algorithm == "sha256":
        expected = 44
    else:
        fail("%s: unsupported integrity algorithm %r" % (context, algorithm))
    if len(encoded) != expected:
        fail("%s: integrity %r has wrong digest length" % (context, value))
    for ch in encoded.elems():
        if ch not in _BASE64_CHARS:
            fail("%s: malformed integrity %r" % (context, value))

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))
    context = "third_party/opencode/source_build/pin.json"
    if type(pin) != "dict":
        fail("%s: top-level value must be an object" % context)
    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset", "strip_prefix"]:
        _require(pin, field, context)
    if pin.get("source_only") != True:
        fail("%s: source_only must be true" % context)
    if "binary" in pin:
        fail("%s: source-only pins must not set 'binary'" % context)
    if pin["upstream"].find("https://") != 0:
        fail("%s: upstream %r is not https" % (context, pin["upstream"]))
    sha256 = pin["sha256"]
    if len(sha256) != 64 or not _is_lower_hex(sha256):
        fail("%s: sha256 %r is not 64 lowercase hex digits" % (context, sha256))
    if pin["asset"] != _upstream_basename(pin["upstream"]):
        fail("%s: asset %r does not match upstream basename %r" % (context, pin["asset"], _upstream_basename(pin["upstream"])))
    _check_relative_path(context, "strip_prefix", pin["strip_prefix"])
    return pin

def _parse_manifest(ctx, pin):
    manifest = json.decode(ctx.read(ctx.attr.manifest))
    context = "third_party/opencode/source_build/npm.lock.json"
    if type(manifest) != "dict":
        fail("%s: top-level value must be an object" % context)
    if manifest.get("schema_version") != 1:
        fail("%s: unsupported schema_version %r" % (context, manifest.get("schema_version")))
    source = manifest.get("source")
    if type(source) != "dict":
        fail("%s: source must be an object" % context)
    if source.get("name") != pin["name"] or source.get("version") != pin["version"]:
        fail("%s: source name/version %r@%r does not match source pin %r@%r" % (
            context,
            source.get("name"),
            source.get("version"),
            pin["name"],
            pin["version"],
        ))

    install = manifest.get("install_scripts")
    if type(install) != "dict":
        fail("%s: install_scripts must be an object" % context)
    if install.get("policy") != "never_run":
        fail("%s: unsupported install_scripts policy %r" % (context, install.get("policy")))
    install_packages = install.get("packages")
    if type(install_packages) != "list":
        fail("%s: install_scripts.packages must be a list" % context)
    script_packages = {}
    for entry in install_packages:
        if type(entry) != "dict":
            fail("%s: install_scripts.packages entries must be objects" % context)
        key = _require(entry, "key", context)
        _require(entry, "name", context)
        _require(entry, "version", context)
        dest = _require(entry, "dest", context)
        _check_relative_path(context, "install_scripts.packages.dest", dest)
        disposition = _require(entry, "disposition", context)
        if disposition != "not_run":
            fail("%s: unsupported install-script disposition %r for %r" % (context, disposition, key))
        if key in script_packages:
            fail("%s: duplicate install_scripts package %r" % (context, key))
        script_packages[key] = entry

    patch_by_package = {}
    patches = manifest.get("patches")
    if type(patches) != "list":
        fail("%s: patches must be a list" % context)
    for patch in patches:
        if type(patch) != "dict":
            fail("%s: patches entries must be objects" % context)
        package = _require(patch, "package", context)
        patch_name = _require(patch, "name", context)
        patch_version = _require(patch, "version", context)
        if package != patch_name + "@" + patch_version:
            fail("%s: patch %r name/version do not match package" % (context, package))
        patch_path = _require(patch, "path", context)
        _check_relative_path(context, "patches.path", patch_path)
        if not patch_path.startswith("patches/"):
            fail("%s: patch path %r must be under patches/" % (context, patch_path))
        sha256 = _require(patch, "sha256", context)
        if len(sha256) != 64 or not _is_lower_hex(sha256):
            fail("%s: patch sha256 %r is not 64 lowercase hex digits" % (context, sha256))
        if package in patch_by_package:
            fail("%s: duplicate patch package %r" % (context, package))
        patch_by_package[package] = patch

    workspace_names = {}
    workspace_paths = {}
    workspace_links = {}
    workspaces = manifest.get("workspaces")
    if type(workspaces) != "list":
        fail("%s: workspaces must be a list" % context)
    for workspace in workspaces:
        if type(workspace) != "dict":
            fail("%s: workspaces entries must be objects" % context)
        name = _require(workspace, "name", context)
        workspace_path = _require(workspace, "path", context)
        link = _require(workspace, "link", context)
        _check_relative_path(context, "workspaces.path", workspace_path)
        _check_relative_path(context, "workspaces.link", link)
        if workspace_path.startswith("node_modules/") or workspace_path.find("/node_modules/") >= 0:
            fail("%s: workspace path %r must not be under node_modules" % (context, workspace_path))
        if not link.startswith("node_modules/"):
            fail("%s: workspace link %r must be under node_modules/" % (context, link))
        if name in workspace_names:
            fail("%s: duplicate workspace name %r" % (context, name))
        if workspace_path in workspace_paths:
            fail("%s: duplicate workspace path %r" % (context, workspace_path))
        if link in workspace_links:
            fail("%s: duplicate workspace link %r" % (context, link))
        workspace_names[name] = True
        workspace_paths[workspace_path] = True
        workspace_links[link] = True

    packages = manifest.get("packages")
    if type(packages) != "list" or len(packages) == 0:
        fail("%s: packages must be a non-empty list" % context)
    seen_keys = {}
    seen_dests = {}
    used_patches = {}
    used_scripts = {}
    for pkg in packages:
        if type(pkg) != "dict":
            fail("%s: packages entries must be objects" % context)
        key = _require(pkg, "key", context)
        name = _require(pkg, "name", context)
        version = _require(pkg, "version", context)
        url = _require(pkg, "url", context)
        integrity = _require(pkg, "integrity", context)
        dest = _require(pkg, "dest", context)
        mode = _require(pkg, "mode", context)
        base = name.split("/")[-1]
        expected_url = "https://registry.npmjs.org/" + name + "/-/" + base + "-" + version + ".tgz"
        if url != expected_url:
            fail("%s: package %r url %r does not match pinned registry URL %r" % (context, key, url, expected_url))
        _check_integrity("%s: package %r" % (context, key), integrity)
        _check_relative_path(context, "packages.dest", dest)
        if not dest.startswith("node_modules/") and dest.find("/node_modules/") < 0:
            fail("%s: package %r destination %r must include node_modules" % (context, key, dest))
        if mode != "full":
            fail("%s: package %r has unsupported extraction mode %r" % (context, key, mode))
        if type(pkg.get("has_install_script")) != "bool":
            fail("%s: package %r has_install_script must be a boolean" % (context, key))
        if pkg["has_install_script"]:
            script_entry = script_packages.get(key)
            if script_entry == None:
                fail("%s: package %r has an install script without a never_run disposition" % (context, key))
            if script_entry.get("name") != name or script_entry.get("version") != version:
                fail("%s: package %r install-script name/version does not match package" % (context, key))
            if script_entry.get("dest") != dest:
                fail("%s: package %r install-script dest %r does not match package dest %r" % (
                    context,
                    key,
                    script_entry.get("dest"),
                    dest,
                ))
            used_scripts[key] = True
        if key in seen_keys:
            fail("%s: duplicate package key %r" % (context, key))
        if dest in seen_dests:
            fail("%s: duplicate package destination %r for %r and %r" % (context, dest, seen_dests[dest], key))
        if dest in workspace_links:
            fail("%s: package destination %r collides with a workspace link" % (context, dest))
        seen_keys[key] = dest
        seen_dests[dest] = key
        if pkg.get("patch") != None:
            patch_path = _require(pkg, "patch", context)
            _check_relative_path(context, "packages.patch", patch_path)
            patch_key = name + "@" + version
            patch = patch_by_package.get(patch_key)
            if patch == None:
                fail("%s: package %r references missing patch %r" % (context, key, patch_path))
            if patch.get("path") != patch_path:
                fail("%s: package %r patch %r does not match patch entry path %r" % (
                    context,
                    key,
                    patch_path,
                    patch.get("path"),
                ))
            used_patches[patch_key] = True
        platform = pkg.get("platform")
        if platform != None:
            if type(platform) != "dict":
                fail("%s: package %r platform must be an object" % (context, key))
            for field in ["os", "cpu", "libc"]:
                values = platform.get(field)
                if values == None:
                    continue
                if type(values) != "list" or len(values) == 0:
                    fail("%s: package %r platform.%s must be a non-empty list" % (context, key, field))
                for value in values:
                    if type(value) != "string" or value == "":
                        fail("%s: package %r platform.%s entries must be non-empty strings" % (context, key, field))

    for package in patch_by_package.keys():
        if not used_patches.get(package, False):
            fail("%s: patch %r is not referenced by any package" % (context, package))
    for script_key in script_packages.keys():
        if not used_scripts.get(script_key, False):
            fail("%s: install_scripts package %r is not referenced by a has_install_script package" % (context, script_key))

    return manifest

def _overlay_files(root):
    files = {}
    pending = [("", root)]
    for _ in range(32):
        if not pending:
            break
        next_pending = []
        for prefix, directory in pending:
            for child in directory.readdir():
                name = child.basename
                relative = name if prefix == "" else prefix + "/" + name
                if child.is_dir:
                    next_pending.append((relative, child))
                else:
                    files[relative] = child
        pending = next_pending
    if pending:
        fail("third_party/opencode/source_build overlay: directory nesting exceeds 32 levels")
    return files

def _install_overlay(ctx):
    root = ctx.path(ctx.attr.overlay)
    if not root.is_dir:
        fail("third_party/opencode/source_build overlay: %s is not a directory" % root)
    files = _overlay_files(root)
    for relative in files.keys():
        ctx.file("source/" + relative, ctx.read(files[relative]))

def _pad6(value):
    text = str(value)
    for _ in range(6):
        if len(text) < 6:
            text = "0" + text
    return text

def _tarball_path(index):
    return _TARBALL_DIR + "/" + _pad6(index) + ".tgz"

def _render_build_file():
    return """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "source",
    srcs = glob(["source/**"]),
)

filegroup(
    name = "npm_tarballs",
    srcs = glob(["npm-tarballs/*.tgz"]) + ["npm_tarballs.json"],
)

filegroup(
    name = "npm_manifest",
    srcs = ["npm_tarballs.json"],
)

filegroup(
    name = "source_package",
    srcs = ["source/package.json"],
)

filegroup(
    name = "npm_packages",
    srcs = glob(["npm-tarballs/*.tgz"]),
)

exports_files(["npm_tarballs.json"])
"""

def _render_tarball_manifest(pin, manifest):
    tarballs = []
    packages = manifest["packages"]
    for index in range(len(packages)):
        pkg = packages[index]
        entry = {
            "key": pkg["key"],
            "name": pkg["name"],
            "version": pkg["version"],
            "dest": pkg["dest"],
            "path": _tarball_path(index),
            "integrity": pkg["integrity"],
        }
        if pkg.get("patch") != None:
            entry["patch"] = pkg["patch"]
        tarballs.append(entry)
    document = {
        "schema_version": 1,
        "source": {
            "name": pin["name"],
            "version": pin["version"],
        },
        "tarballs": tarballs,
    }
    return json.encode(document) + "\n"

def _opencode_archive_impl(ctx):
    pin = _parse_pin(ctx)
    manifest = _parse_manifest(ctx, pin)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
        output = "source",
    )

    package_json = json.decode(ctx.read("source/package.json"))
    if package_json.get("name") != pin["name"] or package_json.get("version") != pin["version"]:
        fail("third_party/opencode/source_build/pin.json: extracted package.json name/version %r@%r does not match pin %r@%r" % (
            package_json.get("name"),
            package_json.get("version"),
            pin["name"],
            pin["version"],
        ))

    _install_overlay(ctx)

    for workspace in manifest["workspaces"]:
        package_path = "source/" + workspace["path"] + "/package.json"
        if not ctx.path(package_path).exists:
            fail("third_party/opencode/source_build/npm.lock.json: workspace %r is missing %s" % (workspace["name"], package_path))

    for patch in manifest["patches"]:
        patch_path = "source/" + patch["path"]
        if not ctx.path(patch_path).exists:
            fail("third_party/opencode/source_build/npm.lock.json: patch %r is missing %s" % (patch["package"], patch_path))

    index = 0
    for pkg in manifest["packages"]:
        ctx.download(
            url = pkg["url"],
            output = _tarball_path(index),
            integrity = pkg["integrity"],
        )
        index = index + 1

    ctx.file("npm_tarballs.json", _render_tarball_manifest(pin, manifest))
    ctx.file("BUILD.bazel", _render_build_file())

_opencode_archive = repository_rule(
    implementation = _opencode_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "manifest": attr.label(
            default = _MANIFEST,
            allow_single_file = True,
        ),
        "overlay": attr.label(
            default = _OVERLAY,
            allow_files = True,
        ),
    },
)

def _opencode_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _opencode_archive(
                name = tag.name,
                pin = tag.pin,
                manifest = tag.manifest,
                overlay = tag.overlay,
            )

opencode = module_extension(
    implementation = _opencode_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
                "manifest": attr.label(default = _MANIFEST, allow_single_file = True),
                "overlay": attr.label(default = _OVERLAY, allow_files = True),
            },
        ),
    },
)
