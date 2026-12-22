"""Build provenance rule backed by Bazel workspace status."""

def _build_info_impl(ctx):
    mode = ctx.attr.mode
    out = ctx.actions.declare_file(ctx.attr.out)
    arguments = [ctx.info_file.path]
    if mode == "rust":
        arguments.extend(["rust", out.path])
    else:
        arguments.append(out.path)
    ctx.actions.run(
        executable = ctx.executable._writer,
        arguments = arguments,
        inputs = [ctx.info_file],
        outputs = [out],
        mnemonic = "BuildInfo",
        progress_message = "Generating %s" % out.path,
    )
    return [DefaultInfo(files = depset([out]))]

build_info = rule(
    implementation = _build_info_impl,
    attrs = {
        "out": attr.string(mandatory = True, doc = "Output file name."),
        "mode": attr.string(
            default = "manifest",
            values = ["manifest", "rust"],
            doc = "Output format: deploy manifest or Rust source.",
        ),
        "_writer": attr.label(
            default = Label("//tools/build_info:build_info_writer"),
            executable = True,
            cfg = "exec",
        ),
    },
)
