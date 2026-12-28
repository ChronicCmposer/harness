"""Npm tarball repository for the pinned Magic Context dashboard lockfile."""

_HEX_DIGITS = "0123456789abcdef"

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _npm_require(mapping, field, context):
    if type(mapping) != "dict":
        fail("%s must be an object" % context)
    value = mapping.get(field)
    if value == None or value == "":
        fail("%s: missing required field %r" % (context, field))
    if type(value) != "string":
        fail("%s: field %r must be a string" % (context, field))
    return value

def _npm_check_relative_path(context, field, value):
    if type(value) != "string" or value == "":
        fail("%s: %s must be a non-empty relative POSIX path" % (context, field))
    if value.startswith("/") or "\\" in value:
        fail("%s: %s %r must be a relative POSIX path" % (context, field, value))
    for part in value.split("/"):
        if part == "" or part == "." or part == "..":
            fail("%s: %s %r must not contain empty, '.' or '..' components" % (context, field, value))

def _npm_check_integrity(context, value):
    if type(value) != "string" or value == "":
        fail("%s: integrity must be a non-empty string" % context)
    index = value.find("-")
    if index <= 0 or index == len(value) - 1:
        fail("%s: malformed integrity %r" % (context, value))
    algorithm = value[:index]
    encoded = value[index + 1:]
    expected = 88 if algorithm == "sha512" else (44 if algorithm == "sha256" else 0)
    if expected == 0:
        fail("%s: unsupported integrity algorithm %r" % (context, algorithm))
    if len(encoded) != expected:
        fail("%s: integrity %r has wrong digest length" % (context, value))
    for ch in encoded.elems():
        if ch not in "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=":
            fail("%s: malformed integrity %r" % (context, value))

def _parse_npm_manifest(ctx):
    manifest = json.decode(ctx.read(ctx.attr.npm_manifest))
    context = "third_party/magic-context-dashboard/npm.lock.json"
    if type(manifest) != "dict":
        fail("%s: top-level value must be an object" % context)
    if manifest.get("schema_version") != 1:
        fail("%s: unsupported schema_version %r" % (context, manifest.get("schema_version")))
    source = manifest.get("source")
    if type(source) != "dict":
        fail("%s: source must be an object" % context)
    _npm_require(source, "name", context + " source")
    _npm_require(source, "version", context + " source")
    if source.get("lockfile_version") != 1 or source.get("config_version") != 1:
        fail("%s: unsupported bun.lock versions" % context)
    for field in ["lock_sha256", "package_json_sha256"]:
        value = _npm_require(source, field, context + " source")
        if len(value) != 64 or not _is_lower_hex(value):
            fail("%s: source.%s must be 64 lowercase hex digits" % (context, field))
    target = source.get("target")
    if type(target) != "dict":
        fail("%s: source.target must be an object" % context)
    for field in ["os", "cpu", "libc"]:
        _npm_require(target, field, context + " source.target")
    install = manifest.get("install_scripts")
    if type(install) != "dict":
        fail("%s: install_scripts must be an object" % context)
    if install.get("policy") != "never_run":
        fail("%s: unsupported install_scripts policy %r" % (context, install.get("policy")))
    install_entries = install.get("packages")
    if type(install_entries) != "list":
        fail("%s: install_scripts.packages must be a list" % context)
    script_packages = {}
    for entry in install_entries:
        if type(entry) != "dict":
            fail("%s: install_scripts.packages entries must be objects" % context)
        key = _npm_require(entry, "key", context)
        _npm_require(entry, "name", context)
        _npm_require(entry, "version", context)
        dest = _npm_require(entry, "dest", context)
        _npm_check_relative_path(context, "install_scripts.packages.dest", dest)
        if entry.get("disposition") != "not_run":
            fail("%s: unsupported install-script disposition %r for %r" % (context, entry.get("disposition"), key))
        if key in script_packages:
            fail("%s: duplicate install_scripts package %r" % (context, key))
        script_packages[key] = entry
    packages = manifest.get("packages")
    if type(packages) != "list" or len(packages) == 0:
        fail("%s: packages must be a non-empty list" % context)
    seen_keys = {}
    seen_dests = {}
    used_scripts = {}
    previous_key = ""
    for pkg in packages:
        if type(pkg) != "dict":
            fail("%s: packages entries must be objects" % context)
        key = _npm_require(pkg, "key", context)
        name = _npm_require(pkg, "name", context)
        version = _npm_require(pkg, "version", context)
        url = _npm_require(pkg, "url", context)
        integrity = _npm_require(pkg, "integrity", context)
        dest = _npm_require(pkg, "dest", context)
        if previous_key != "" and key <= previous_key:
            fail("%s: packages keys are not strictly sorted at %r" % (context, key))
        previous_key = key
        base = name.split("/")[-1]
        expected_url = "https://registry.npmjs.org/" + name + "/-/" + base + "-" + version + ".tgz"
        if url != expected_url:
            fail("%s: package %r url %r does not match pinned registry URL %r" % (context, key, url, expected_url))
        _npm_check_integrity("%s: package %r" % (context, key), integrity)
        _npm_check_relative_path(context, "packages.dest", dest)
        if not dest.startswith("node_modules/") and dest.find("/node_modules/") < 0:
            fail("%s: package %r destination %r must include node_modules" % (context, key, dest))
        if pkg.get("mode") != "full":
            fail("%s: package %r has unsupported extraction mode %r" % (context, key, pkg.get("mode")))
        if type(pkg.get("has_install_script")) != "bool":
            fail("%s: package %r has_install_script must be a boolean" % (context, key))
        if pkg["has_install_script"]:
            script_entry = script_packages.get(key)
            if script_entry == None:
                fail("%s: package %r has an install script without a never_run disposition" % (context, key))
            if script_entry.get("name") != name or script_entry.get("version") != version or script_entry.get("dest") != dest:
                fail("%s: package %r install-script entry does not match package" % (context, key))
            used_scripts[key] = True
        if key in seen_keys:
            fail("%s: duplicate package key %r" % (context, key))
        if dest in seen_dests:
            fail("%s: duplicate package destination %r for %r and %r" % (context, dest, seen_dests[dest], key))
        seen_keys[key] = dest
        seen_dests[dest] = key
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
    for key in script_packages.keys():
        if not used_scripts.get(key, False):
            fail("%s: install_scripts package %r is not referenced by a has_install_script package" % (context, key))
    return manifest

def _npm_tarball_name(index):
    text = str(index)
    for _ in range(6):
        if len(text) < 6:
            text = "0" + text
    return "npm-tarballs/" + text + ".tgz"

def _dashboard_npm_impl(ctx):
    manifest = _parse_npm_manifest(ctx)
    index = 0
    for pkg in manifest["packages"]:
        ctx.download(
            url = pkg["url"],
            output = _npm_tarball_name(index),
            integrity = pkg["integrity"],
        )
        index = index + 1
    ctx.file("BUILD.bazel", """package(default_visibility = ["//visibility:public"])

filegroup(
    name = "npm_tarballs",
    srcs = glob(["npm-tarballs/*.tgz"]),
)
""")

_dashboard_npm = repository_rule(
    implementation = _dashboard_npm_impl,
    attrs = {
        "npm_manifest": attr.label(
            default = Label("//third_party/magic-context-dashboard:npm.lock.json"),
            allow_single_file = True,
        ),
    },
    doc = "Downloads the pinned Magic Context dashboard npm tarballs into an external repository.",
)

def dashboard_npm(name, npm_manifest):
    _dashboard_npm(name = name, npm_manifest = npm_manifest)
