def _relative_path(source, strip_prefix):
    marker = "/" + strip_prefix + "/"
    at = source.find(marker)
    if at >= 0:
        return source[at + len(marker):]
    prefix = strip_prefix + "/"
    if source.startswith(prefix):
        return source[len(prefix):]
    fail("stdlib_archive: input %r is not under %r" % (source, strip_prefix))

def _stdlib_archive_impl(ctx):
    out = ctx.actions.declare_file(ctx.label.name + ".zip")
    pairs = []
    for source in ctx.files.srcs:
        rel = _relative_path(source.path, ctx.attr.strip_prefix)
        pairs.append((rel, source.path))
    pairs = sorted(pairs)
    args = ctx.actions.args()
    args.add("pack")
    args.add(out.path)
    for rel, source in pairs:
        args.add(rel)
        args.add(source)
    ctx.actions.run(
        executable = ctx.executable._packer,
        arguments = [args],
        inputs = ctx.files.srcs,
        outputs = [out],
        mnemonic = "StdlibArchive",
        progress_message = "Packing deterministic stdlib archive %s" % ctx.label.name,
    )
    return [DefaultInfo(files = depset([out]))]

stdlib_archive = rule(
    implementation = _stdlib_archive_impl,
    attrs = {
        "srcs": attr.label_list(
            allow_files = True,
            mandatory = True,
        ),
        "strip_prefix": attr.string(mandatory = True),
        "_packer": attr.label(
            default = Label("@//tools/stdlib_archive:stdlib_archive"),
            executable = True,
            cfg = "exec",
        ),
    },
)
