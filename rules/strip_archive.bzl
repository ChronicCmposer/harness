def _strip_archive_impl(ctx):
    out = ctx.actions.declare_file(ctx.attr.out)
    args = ctx.actions.args()
    args.add("--strip-unneeded")
    args.add("-o")
    args.add(out)
    args.add(ctx.file.src)
    ctx.actions.run(
        executable = ctx.file._strip,
        arguments = [args],
        inputs = [ctx.file.src],
        outputs = [out],
        tools = [ctx.file._strip],
        mnemonic = "StripArchive",
        progress_message = "Stripping unneeded symbols from %s" % out.path,
    )
    return [DefaultInfo(files = depset([out]))]


strip_archive = rule(
    implementation = _strip_archive_impl,
    attrs = {
        "src": attr.label(
            allow_single_file = True,
            mandatory = True,
        ),
        "out": attr.string(mandatory = True),
        "_strip": attr.label(
            allow_single_file = True,
            default = Label("//third_party/llvm-strip:strip_file"),
            cfg = "exec",
        ),
    },
)
