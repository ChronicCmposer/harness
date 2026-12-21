def _bun_toolchain_impl(ctx):
    return [platform_common.ToolchainInfo(bun = ctx.executable.bun)]

bun_toolchain = rule(
    implementation = _bun_toolchain_impl,
    attrs = {
        "bun": attr.label(
            allow_single_file = True,
            executable = True,
            cfg = "exec",
            mandatory = True,
        ),
    },
    doc = "Declares the pinned Bun executable as a Bazel execution toolchain.",
)
