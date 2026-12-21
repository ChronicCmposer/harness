def _tar_extract_impl(ctx):
    out = ctx.actions.declare_directory(ctx.label.name)
    args = ctx.actions.args()
    args.add(ctx.file.src.path)
    args.add(out.path)
    args.add(ctx.attr.strip_prefix)
    for include in ctx.attr.include:
        args.add(include)
    ctx.actions.run(
        executable = ctx.executable._tool,
        arguments = [args],
        inputs = [ctx.file.src],
        outputs = [out],
        mnemonic = "TarExtract",
        progress_message = "Extracting %s from %s" % (ctx.label.name, ctx.file.src.basename),
    )
    return [DefaultInfo(files = depset([out]))]

tar_extract = rule(
    implementation = _tar_extract_impl,
    attrs = {
        "_tool": attr.label(
            default = Label("@//tools/tar_slice:tar_extract"),
            executable = True,
            cfg = "exec",
        ),
        "include": attr.string_list(
            doc = "Exact archive paths or trailing-slash directory prefixes to extract.",
        ),
        "src": attr.label(
            allow_single_file = True,
            mandatory = True,
        ),
        "strip_prefix": attr.string(
            mandatory = True,
        ),
    },
)
