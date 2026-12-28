_FRONTEND_OUTPUTS = provider(fields = ["dist", "assets_rs"])
_BUN_TOOLCHAIN = "//third_party/bun:toolchain_type"

def _relative_source_path(path):
    if path.startswith("external/"):
        parts = path.split("/", 2)
        if len(parts) != 3:
            fail("dashboard frontend source input %s has an invalid external path" % path)
        path = parts[2]
    if path == "" or path.startswith("/") or "\\" in path:
        fail("dashboard frontend source input %s has an invalid relative path" % path)
    for part in path.split("/"):
        if part == "" or part == "." or part == "..":
            fail("dashboard frontend source input %s has an invalid relative path" % path)
    return path

def _write_source_manifest(ctx):
    entries = []
    seen = {}
    for source_file in ctx.files.source:
        relative = _relative_source_path(source_file.path)
        if relative == "" or "\t" in relative or "\n" in relative:
            fail("dashboard frontend source input %s has an invalid relative path" % source_file.path)
        if relative in seen:
            fail("dashboard frontend source input %s is duplicated" % relative)
        seen[relative] = True
        entries.append(relative + "\t" + source_file.path)
    if not entries:
        fail("dashboard frontend source filegroup is empty")
    manifest = ctx.actions.declare_file(ctx.label.name + ".source_manifest")
    ctx.actions.write(manifest, "\n".join(sorted(entries)) + "\n")
    return manifest

def _tarballs_directory(tarball_files):
    if not tarball_files:
        fail("dashboard npm tarball filegroup is empty")
    directory = tarball_files[0].dirname
    for tarball_file in tarball_files:
        if tarball_file.dirname != directory:
            fail("dashboard tarball %s is not in directory %s" % (tarball_file.path, directory))
    return directory

def _sanitized_env():
    return {
        "HOME": "/nonexistent",
        "PATH": "/nonexistent",
        "NO_COLOR": "1",
        "BUN_DISABLE_TELEMETRY": "1",
        "DO_NOT_TRACK": "1",
    }

def _frontend_build_impl(ctx):
    source_manifest = _write_source_manifest(ctx)
    tarballs_dir = _tarballs_directory(ctx.files.tarballs)
    bun = ctx.toolchains[_BUN_TOOLCHAIN].bun
    dist = ctx.actions.declare_directory("frontend.dist")
    assets_rs = ctx.actions.declare_file("frontend_assets.rs")
    args = ctx.actions.args()
    args.add("build")
    args.add("--source-manifest", source_manifest.path)
    args.add("--tarballs", tarballs_dir)
    args.add("--npm-manifest", ctx.file.manifest.path)
    args.add("--bun", bun.path)
    args.add("--out-dist", dist.path)
    args.add("--out-assets", assets_rs.path)
    inputs = depset(
        [source_manifest, ctx.file.manifest],
        transitive = [
            ctx.attr.source[DefaultInfo].files,
            ctx.attr.tarballs[DefaultInfo].files,
        ],
    )
    ctx.actions.run(
        executable = ctx.executable._builder,
        arguments = [args],
        inputs = inputs,
        outputs = [dist, assets_rs],
        tools = [
            ctx.attr._builder[DefaultInfo].files_to_run,
            bun,
        ],
        env = _sanitized_env(),
        use_default_shell_env = False,
        mnemonic = "DashboardFrontendBuild",
        progress_message = "Building Magic Context dashboard frontend from pinned source",
    )
    return [
        DefaultInfo(files = depset([dist, assets_rs])),
        _FRONTEND_OUTPUTS(dist = dist, assets_rs = assets_rs),
    ]

frontend_build = rule(
    implementation = _frontend_build_impl,
    attrs = {
        "source": attr.label(allow_files = True, mandatory = True),
        "tarballs": attr.label(allow_files = True, mandatory = True),
        "manifest": attr.label(allow_single_file = True, mandatory = True),
        "_builder": attr.label(
            default = Label("//third_party/magic-context-dashboard:frontend_tool"),
            executable = True,
            cfg = "exec",
        ),
    },
    toolchains = [_BUN_TOOLCHAIN],
    doc = "Assembles pinned npm tarballs offline and builds the Magic Context dashboard SPA and Rust asset module.",
)

def _frontend_output_impl(ctx):
    outputs = ctx.attr.build[_FRONTEND_OUTPUTS]
    selected = outputs.dist if ctx.attr.output == "dist" else outputs.assets_rs
    return [DefaultInfo(files = depset([selected]))]

frontend_output = rule(
    implementation = _frontend_output_impl,
    attrs = {
        "build": attr.label(providers = [_FRONTEND_OUTPUTS], mandatory = True),
        "output": attr.string(values = ["dist", "assets_rs"], mandatory = True),
    },
    doc = "Selects one declared output of a dashboard frontend build.",
)
