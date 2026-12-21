_BUILD_TOOL = Label("//third_party/opencode/source_build/opencode_build_tool:opencode_build_tool")
_ASSEMBLER = Label("//third_party/opencode/source_build/opencode_node_modules:opencode_node_modules")
_BUN_TOOLCHAIN = "//third_party/bun:toolchain_type"

def _write_source_manifest(ctx, package_path, source_files):
    suffix = "package.json"
    if not package_path.endswith("/source/" + suffix):
        fail("opencode source package %s is not under source/package.json" % package_path)
    prefix = package_path[:len(package_path) - len(suffix)]
    entries = []
    for source_file in source_files:
        if not source_file.path.startswith(prefix):
            fail("opencode source input %s is outside %s" % (source_file.path, prefix))
        relative = source_file.path[len(prefix):]
        if relative == "" or "\t" in relative or "\n" in relative:
            fail("opencode source input %s has an invalid relative path" % source_file.path)
        entries.append(relative + "\t" + source_file.path)
    if not entries:
        fail("opencode source input filegroup is empty")
    manifest = ctx.actions.declare_file(ctx.label.name + ".source_manifest")
    ctx.actions.write(manifest, "\n".join(sorted(entries)) + "\n")
    return manifest

def _write_overlay_manifest(ctx, overlay_files):
    if not overlay_files:
        fail("opencode overlay filegroup is empty")
    marker = "/overlay/"
    first_path = overlay_files[0].path
    marker_index = first_path.find(marker)
    if marker_index < 0:
        fail("opencode overlay file %s is not under an overlay/ directory" % first_path)
    prefix = first_path[:marker_index + len(marker)]
    entries = []
    for overlay_file in overlay_files:
        if not overlay_file.path.startswith(prefix):
            fail("opencode overlay input %s is outside %s" % (overlay_file.path, prefix))
        relative = overlay_file.path[len(prefix):]
        if relative == "" or "\t" in relative or "\n" in relative:
            fail("opencode overlay input %s has an invalid relative path" % overlay_file.path)
        entries.append(relative + "\t" + overlay_file.path)
    manifest = ctx.actions.declare_file(ctx.label.name + ".overlay_manifest")
    ctx.actions.write(manifest, "\n".join(sorted(entries)) + "\n")
    return manifest

def _tarballs_directory(tarball_files):
    if not tarball_files:
        fail("opencode npm tarball filegroup is empty")
    directory = tarball_files[0].dirname
    for tarball_file in tarball_files:
        if tarball_file.dirname != directory:
            fail("opencode tarball %s is not in directory %s" % (tarball_file.path, directory))
    return directory

def _sanitized_env():
    return {
        "HOME": "/nonexistent",
        "PATH": "/nonexistent",
        "NO_COLOR": "1",
        "BUN_DISABLE_TELEMETRY": "1",
        "DO_NOT_TRACK": "1",
    }

def _opencode_build_impl(ctx):
    source_files = ctx.attr.source[DefaultInfo].files.to_list()
    overlay_files = ctx.attr.overlay[DefaultInfo].files.to_list()
    tarball_files = ctx.attr.tarballs[DefaultInfo].files.to_list()
    source_manifest = _write_source_manifest(ctx, ctx.file.source_package.path, source_files)
    overlay_manifest = _write_overlay_manifest(ctx, overlay_files)
    tarballs_dir = _tarballs_directory(tarball_files)
    bun = ctx.toolchains[_BUN_TOOLCHAIN].bun
    out = ctx.outputs.executable

    args = ctx.actions.args()
    args.add("build")
    args.add("--source-manifest", source_manifest.path)
    args.add("--overlay-manifest", overlay_manifest.path)
    args.add("--tarballs", tarballs_dir)
    args.add("--npm-manifest", ctx.file.manifest.path)
    args.add("--assembler", ctx.executable._assembler.path)
    args.add("--bun", bun.path)
    args.add("--out", out.path)
    args.add("--expect-version", ctx.attr.expect_version)
    args.add("--target", ctx.attr.target)

    inputs = depset(
        [
            source_manifest,
            overlay_manifest,
            ctx.file.source_package,
            ctx.file.manifest,
        ],
        transitive = [
            ctx.attr.source[DefaultInfo].files,
            ctx.attr.overlay[DefaultInfo].files,
            ctx.attr.tarballs[DefaultInfo].files,
        ],
    )
    ctx.actions.run(
        executable = ctx.executable._builder,
        arguments = [args],
        inputs = inputs,
        outputs = [out],
        tools = [
            ctx.attr._builder[DefaultInfo].files_to_run,
            ctx.attr._assembler[DefaultInfo].files_to_run,
            bun,
        ],
        env = _sanitized_env(),
        use_default_shell_env = False,
        mnemonic = "OpenCodeSourceBuild",
        progress_message = "Building OpenCode %s from pinned source" % ctx.attr.expect_version,
    )
    return [DefaultInfo(executable = out, files = depset([out]))]

opencode_build = rule(
    implementation = _opencode_build_impl,
    executable = True,
    attrs = {
        "source": attr.label(
            allow_files = True,
            mandatory = True,
        ),
        "source_package": attr.label(
            allow_single_file = True,
            mandatory = True,
        ),
        "overlay": attr.label(
            allow_files = True,
            mandatory = True,
        ),
        "tarballs": attr.label(
            allow_files = True,
            mandatory = True,
        ),
        "manifest": attr.label(
            allow_single_file = True,
            mandatory = True,
        ),
        "expect_version": attr.string(mandatory = True),
        "target": attr.string(mandatory = True),
        "_builder": attr.label(
            default = _BUILD_TOOL,
            executable = True,
            cfg = "exec",
        ),
        "_assembler": attr.label(
            default = _ASSEMBLER,
            executable = True,
            cfg = "exec",
        ),
    },
    toolchains = [_BUN_TOOLCHAIN],
    doc = "Builds OpenCode from the staged pinned source and offline npm tarballs with the pinned Bun toolchain.",
)

def _opencode_smoke_impl(ctx):
    binary = ctx.file.binary
    report = ctx.actions.declare_file(ctx.label.name + ".txt")
    args = ctx.actions.args()
    args.add("smoke")
    args.add("--binary", binary.path)
    args.add("--expect-version", ctx.attr.expect_version)
    args.add("--expect-bun-version", ctx.attr.expect_bun_version)
    args.add("--report", report.path)
    ctx.actions.run(
        executable = ctx.executable._smoke_tool,
        arguments = [args],
        inputs = [binary],
        tools = [
            ctx.attr._smoke_tool[DefaultInfo].files_to_run,
            binary,
        ],
        outputs = [report],
        env = _sanitized_env(),
        use_default_shell_env = False,
        mnemonic = "OpenCodeSourceSmoke",
        progress_message = "Smoke testing source-built OpenCode %s" % ctx.attr.expect_version,
    )
    return [DefaultInfo(files = depset([report]))]

opencode_smoke = rule(
    implementation = _opencode_smoke_impl,
    attrs = {
        "binary": attr.label(
            allow_single_file = True,
            executable = True,
            cfg = "exec",
            mandatory = True,
        ),
        "expect_version": attr.string(mandatory = True),
        "expect_bun_version": attr.string(mandatory = True),
        "_smoke_tool": attr.label(
            default = _BUILD_TOOL,
            executable = True,
            cfg = "exec",
        ),
    },
    doc = "Runs the source-built OpenCode binary in the sandbox and asserts version, Bun wrapper mode, and ELF architecture.",
)
