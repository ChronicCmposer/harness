load("@rules_rs//rs:rust_binary.bzl", "rust_binary")

def _deploy_binary_root_impl(ctx):
    main_file = ctx.file.main
    lines = []
    for src in sorted(ctx.files.srcs, key = lambda file: file.basename):
        if src.basename == main_file.basename and src.path == main_file.path:
            continue
        module = src.basename[:-3].replace("-", "_")
        lines.append("#[path = \"%s\"]" % src.basename)
        lines.append("mod %s;" % module)
    lines.append("include!(\"%s\");" % main_file.basename)
    for check in ctx.attr.checks:
        crate = check.label.name.replace("-", "_")
        lines.append("use %s as _;" % crate)
        lines.append("#[used]")
        lines.append("static _ANCHOR_%s: fn() -> *const () = %s::__harness_deploy_check_anchor;" % (
            crate.upper(),
            crate,
        ))
    out = ctx.actions.declare_file(ctx.label.name + ".rs")
    ctx.actions.write(out, "\n".join(lines) + "\n")
    return [DefaultInfo(files = depset([out]))]

_deploy_binary_root = rule(
    implementation = _deploy_binary_root_impl,
    attrs = {
        "checks": attr.label_list(mandatory = True),
        "main": attr.label(
            allow_single_file = [".rs"],
            mandatory = True,
        ),
        "srcs": attr.label_list(
            allow_files = [".rs"],
            mandatory = True,
        ),
    },
)

def deploy_binary(name, checks = [], **kwargs):
    srcs = list(kwargs.pop("srcs", []))
    deps = list(kwargs.pop("deps", []))
    if checks:
        if "main.rs" not in srcs:
            fail("deploy_binary %s requires main.rs in srcs" % name)
        root_name = name + "_deploy_root"
        _deploy_binary_root(
            name = root_name,
            checks = checks,
            main = "main.rs",
            srcs = srcs,
        )
        deps.extend(checks)
        kwargs["crate_root"] = ":" + root_name
        srcs.append(":" + root_name)
    rust_binary(
        name = name,
        srcs = srcs,
        deps = deps,
        **kwargs
    )

def _plugin_index_impl(ctx):
    if len(ctx.attr.names) != len(ctx.files.plugins):
        fail("plugin_index %s: names (%d) and plugins (%d) must have the same length" % (
            ctx.label.name,
            len(ctx.attr.names),
            len(ctx.files.plugins),
        ))
    args = ctx.actions.args()
    args.add("-out", ctx.outputs.out)
    for name, archive in zip(ctx.attr.names, ctx.files.plugins):
        args.add("%s=%s.tar.gz=%s" % (name, name, archive.path))
    ctx.actions.run(
        executable = ctx.executable._tool,
        arguments = [args],
        inputs = ctx.files.plugins,
        outputs = [ctx.outputs.out],
        mnemonic = "PluginIndex",
        progress_message = "Building plugin index %s" % ctx.outputs.out.short_path,
    )
    return [DefaultInfo(files = depset([ctx.outputs.out]))]

_plugin_index = rule(
    implementation = _plugin_index_impl,
    attrs = {
        "names": attr.string_list(mandatory = True),
        "out": attr.output(mandatory = True),
        "plugins": attr.label_list(
            allow_files = True,
            mandatory = True,
        ),
        "_tool": attr.label(
            default = Label("//tools/plugin_index:plugin_index"),
            executable = True,
            cfg = "exec",
        ),
    },
)

def plugin_index(name, out, names, plugins, **kwargs):
    _plugin_index(
        name = name,
        out = out,
        names = names,
        plugins = plugins,
        **kwargs
    )
