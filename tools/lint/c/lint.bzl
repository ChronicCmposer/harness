"""Collector aspect and single gate rule for the C no-comments lint.

The aspect reads each C target's ``srcs`` and ``hdrs`` and returns the ``.c``
and ``.h`` files it finds. The gate unions those depsets (deduplicating shared
sources), declares one cached tool action per unique file, and hands a manifest
of ``(verdict, log)`` pairs to the Go ``gate_runner`` via
``RunEnvironmentInfo``.

``_tool`` runs inside the build action, so it is ``cfg = "exec"``. ``_runner``
is the test executable in the target configuration.
"""

_SrcsInfo = provider(fields = ["files"])

_SOURCE_SUFFIXES = (".c", ".h")


def _is_c_source(file):
    for suffix in _SOURCE_SUFFIXES:
        if file.basename.endswith(suffix):
            return True
    return False


def _srcs_aspect_impl(target, ctx):
    files = []
    for attr_name in ("srcs", "hdrs"):
        for dep in getattr(ctx.rule.attr, attr_name, []):
            for f in dep.files.to_list():
                if _is_c_source(f):
                    files.append(f)
    return [_SrcsInfo(files = depset(files))]


srcs_aspect = aspect(implementation = _srcs_aspect_impl)


def _output_stem(short_path):
    return short_path.replace("_", "__").replace("/", "_s")


def _gate_impl(ctx):
    files = depset(
        transitive = [t[_SrcsInfo].files for t in ctx.attr.targets],
    ).to_list()
    files = sorted(files, key = lambda f: f.short_path)

    verdicts = []
    logs = []
    manifest_lines = []
    for f in files:
        stem = _output_stem(f.short_path)
        verdict = ctx.actions.declare_file("_verdicts/" + stem + ".verdict")
        log = ctx.actions.declare_file("_verdicts/" + stem + ".log")
        args = ctx.actions.args()
        args.add("--log", log)
        args.add("--exit-code", verdict)
        args.add("--name", f.short_path)
        args.add(f)
        ctx.actions.run(
            executable = ctx.executable._tool,
            arguments = [args],
            inputs = [f],
            outputs = [verdict, log],
            mnemonic = "CNoComments",
            progress_message = "C no-comments lint %s" % f.short_path,
        )
        verdicts.append(verdict)
        logs.append(log)
        manifest_lines.append("%s\t%s" % (verdict.short_path, log.short_path))

    manifest = ctx.actions.declare_file(ctx.label.name + ".manifest")
    ctx.actions.write(manifest, "\n".join(manifest_lines) + "\n")

    runner = ctx.actions.declare_file(ctx.label.name)
    ctx.actions.symlink(
        output = runner,
        target_file = ctx.executable._runner,
        is_executable = True,
    )

    runfiles = ctx.runfiles(files = [runner, manifest] + verdicts + logs)
    runfiles = runfiles.merge(ctx.attr._runner[DefaultInfo].default_runfiles)

    return [
        DefaultInfo(
            files = depset([runner]),
            executable = runner,
            runfiles = runfiles,
        ),
        RunEnvironmentInfo(
            environment = {
                "C_NO_COMMENTS_MANIFEST": manifest.short_path,
            },
        ),
    ]


no_comments_test = rule(
    implementation = _gate_impl,
    test = True,
    attrs = {
        "targets": attr.label_list(aspects = [srcs_aspect]),
        "_tool": attr.label(
            executable = True,
            cfg = "exec",
            default = Label("//tools/lint/c:no_comments_tool"),
        ),
        "_runner": attr.label(
            executable = True,
            cfg = "target",
            default = Label("//tools/lint/c:gate_runner"),
        ),
    },
)
