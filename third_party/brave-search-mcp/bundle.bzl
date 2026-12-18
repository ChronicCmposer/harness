"""Bazel rule that bundles the pinned brave-search-mcp tree with Bun."""

def _find_entry(files, entry):
    matches = [f for f in files if f.path == entry or f.path.endswith("/" + entry)]
    if len(matches) != 1:
        fail("bun_bundle: expected exactly one entry point matching %r, found %d" % (entry, len(matches)))
    return matches[0]

def _bun_bundle_impl(ctx):
    entry = _find_entry(ctx.files.srcs, ctx.attr.entry)
    out = ctx.actions.declare_file(ctx.attr.out)
    ctx.actions.run(
        executable = ctx.executable.bun,
        arguments = [
            "build",
            entry.path,
            "--target=bun",
            "--format=esm",
            "--outfile=" + out.path,
        ],
        inputs = ctx.files.srcs,
        outputs = [out],
        env = {
            "BUN_BE_BUN": "1",
            "HOME": "/nonexistent",
            "PATH": "/nonexistent",
        },
        mnemonic = "BunBundle",
        progress_message = "Bundling Brave Search MCP server with pinned OpenCode Bun mode",
        tools = [ctx.attr.bun.files_to_run],
        use_default_shell_env = False,
    )
    return [DefaultInfo(files = depset([out]))]

bun_bundle = rule(
    implementation = _bun_bundle_impl,
    attrs = {
        "srcs": attr.label_list(
            mandatory = True,
            allow_files = True,
        ),
        "entry": attr.string(mandatory = True),
        "out": attr.string(mandatory = True),
        "bun": attr.label(
            mandatory = True,
            executable = True,
            cfg = "exec",
            allow_files = True,
        ),
    },
    doc = "Runs the pinned OpenCode binary in Bun mode to bundle a pinned node_modules tree into one JS file.",
)
