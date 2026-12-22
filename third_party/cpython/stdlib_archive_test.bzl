def _stdlib_archive_test_impl(ctx):
    verifier = ctx.executable._verifier
    inputs = [ctx.file.archive, ctx.file.rebuild]
    ctx.actions.symlink(
        output = ctx.outputs.executable,
        target_file = verifier,
        is_executable = True,
    )
    runfiles = ctx.runfiles(files = inputs + [verifier])
    runfiles = runfiles.merge(ctx.attr._verifier[DefaultInfo].default_runfiles)
    environment = RunEnvironmentInfo(
        environment = {
            "STDLIB_ARCHIVE": ctx.file.archive.short_path,
            "STDLIB_ARCHIVE_REBUILD": ctx.file.rebuild.short_path,
        },
    )
    return [
        DefaultInfo(
            executable = ctx.outputs.executable,
            runfiles = runfiles,
        ),
        environment,
    ]

stdlib_archive_test = rule(
    implementation = _stdlib_archive_test_impl,
    test = True,
    attrs = {
        "archive": attr.label(allow_single_file = True, mandatory = True),
        "rebuild": attr.label(allow_single_file = True, mandatory = True),
        "_verifier": attr.label(
            default = Label("@//tools/stdlib_archive:stdlib_archive"),
            executable = True,
            cfg = "exec",
        ),
    },
)
