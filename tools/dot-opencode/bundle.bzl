def _opencode_bundle_impl(ctx):
    output = ctx.actions.declare_file(ctx.attr.out)
    args = ctx.actions.args()
    args.add("build")
    args.add(ctx.file.entry.path)
    args.add("--target=node")
    args.add("--format=esm")
    args.add("--outfile=" + output.path)
    for external in ctx.attr.externals:
        args.add("--external=" + external)
    ctx.actions.run(
        executable = ctx.executable.bun,
        arguments = [args],
        inputs = depset([ctx.file.entry] + ctx.files.srcs),
        outputs = [output],
        mnemonic = "OpenCodePluginBundle",
        progress_message = "Bundling OpenCode plugin %s" % ctx.label,
        tools = [ctx.executable.bun],
    )
    return [DefaultInfo(files = depset([output]))]

opencode_bundle = rule(
    implementation = _opencode_bundle_impl,
    attrs = {
        "entry": attr.label(allow_single_file = True, mandatory = True),
        "bun": attr.label(
            allow_single_file = True,
            cfg = "exec",
            executable = True,
            mandatory = True,
        ),
        "externals": attr.string_list(default = []),
        "out": attr.string(mandatory = True),
        "srcs": attr.label_list(allow_files = True),
    },
)
