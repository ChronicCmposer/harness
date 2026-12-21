def _compressed_asset_impl(ctx):
    out = ctx.actions.declare_file(ctx.label.name + ".deflate")
    ctx.actions.run(
        executable = ctx.executable._packer,
        arguments = [ctx.file.src.path, out.path],
        inputs = [ctx.file.src],
        outputs = [out],
        mnemonic = "CompressAsset",
        progress_message = "Compressing %s" % ctx.file.src.short_path,
    )
    return [DefaultInfo(files = depset([out]))]

compressed_asset = rule(
    implementation = _compressed_asset_impl,
    attrs = {
        "src": attr.label(
            allow_single_file = True,
            mandatory = True,
        ),
        "_packer": attr.label(
            default = Label("//tools/asset_pack:asset_pack"),
            executable = True,
            cfg = "exec",
        ),
    },
)
