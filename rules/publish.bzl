load("@rules_go//go:def.bzl", "go_binary")

_DEPLOYMENT_PREFIX = "deployments"

def _archive_runfiles_impl(ctx):
    root_symlinks = {}
    for archive in ctx.files.archives:
        key = _DEPLOYMENT_PREFIX + "/" + archive.basename
        if key in root_symlinks:
            fail("duplicate deployment archive %q" % key)
        root_symlinks[key] = archive

    return [DefaultInfo(
        runfiles = ctx.runfiles(root_symlinks = root_symlinks),
    )]

_archive_runfiles = rule(
    implementation = _archive_runfiles_impl,
    attrs = {
        "archives": attr.label_list(
            mandatory = True,
            allow_files = True,
        ),
    },
)

def publish(name, archives, **kwargs):
    runfiles_name = name + "_runfiles"
    _archive_runfiles(
        name = runfiles_name,
        archives = archives,
    )
    go_binary(
        name = name,
        srcs = [Label("//rules:publish.go")],
        data = [":" + runfiles_name],
        deps = ["@rules_go//go/runfiles"],
        **kwargs
    )
