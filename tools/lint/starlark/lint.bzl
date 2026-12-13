"""Per-file Starlark lint test rule.

Runs the lint tool once per source file in its own action, records each verdict
and log, and reports every failure from a single Go test runner.
"""

def _starlark_lint_test_impl(ctx):
    if ctx.attr.names and len(ctx.attr.names) != len(ctx.files.srcs):
        fail("names has %d entries but srcs has %d" % (len(ctx.attr.names), len(ctx.files.srcs)))
    manifest_lines = []
    artifacts = []
    for i, src in enumerate(ctx.files.srcs):
        display = ctx.attr.names[i] if ctx.attr.names else src.short_path
        base = ctx.label.name + ".verdicts/f" + str(i)
        exit_code = ctx.actions.declare_file(base + ".exit_code")
        log = ctx.actions.declare_file(base + ".log")
        args = ctx.actions.args()
        args.add("--log")
        args.add(log)
        args.add("--exit-code")
        args.add(exit_code)
        args.add("--name")
        args.add(display)
        args.add(src)
        ctx.actions.run(
            executable = ctx.executable.tool,
            arguments = [args],
            inputs = [src],
            outputs = [exit_code, log],
            mnemonic = "StarlarkLint",
            progress_message = "Linting %s" % display,
        )
        manifest_lines.append("%s\t%s\t%s" % (display, exit_code.short_path, log.short_path))
        artifacts.extend([exit_code, log])

    manifest = ctx.actions.declare_file(ctx.label.name + ".manifest")
    ctx.actions.write(manifest, "\n".join(manifest_lines) + "\n")
    launcher = ctx.actions.declare_file(ctx.label.name)
    ctx.actions.symlink(
        output = launcher,
        target_file = ctx.executable.runner,
        is_executable = True,
    )
    runfiles = ctx.runfiles(files = artifacts + [manifest])
    runfiles = runfiles.merge(ctx.attr.runner[DefaultInfo].default_runfiles)
    return [
        DefaultInfo(executable = launcher, runfiles = runfiles),
        testing.TestEnvironment(environment = {"STARLARK_LINT_MANIFEST": manifest.short_path}),
    ]

starlark_lint_test = rule(
    implementation = _starlark_lint_test_impl,
    test = True,
    attrs = {
        "srcs": attr.label_list(allow_files = True, mandatory = True),
        "names": attr.string_list(default = []),
        "tool": attr.label(mandatory = True, executable = True, cfg = "exec"),
        "runner": attr.label(mandatory = True, executable = True, cfg = "target"),
    },
)
