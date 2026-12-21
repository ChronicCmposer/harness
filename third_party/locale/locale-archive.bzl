def _locale_archive_impl(ctx):
    out = ctx.actions.declare_file(ctx.label.name)
    locale_sources = ctx.attr.locale_sources[DefaultInfo].files.to_list()
    if not locale_sources:
        fail("third_party/locale: locale_sources must not be empty")
    locales_dir = locale_sources[0].dirname
    for source in locale_sources:
        if source.dirname != locales_dir:
            fail("third_party/locale: all locale sources must share one directory")

    args = ctx.actions.args()
    args.add(ctx.file.localedef.path)
    args.add(ctx.file.loader.path)
    args.add(ctx.file.libc.dirname)
    args.add(locales_dir)
    args.add(ctx.file.charmap.path)
    args.add(out.path)

    ctx.actions.run(
        executable = ctx.executable.tool,
        arguments = [args],
        inputs = depset(
            [
                ctx.file.localedef,
                ctx.file.loader,
                ctx.file.libc,
                ctx.file.charmap,
            ],
            transitive = [ctx.attr.locale_sources[DefaultInfo].files],
        ),
        outputs = [out],
        tools = [ctx.attr.tool[DefaultInfo].files_to_run],
        mnemonic = "LocaleArchive",
        progress_message = "Generating en_US.UTF-8 locale archive",
    )
    return [DefaultInfo(files = depset([out]))]

locale_archive = rule(
    implementation = _locale_archive_impl,
    attrs = {
        "charmap": attr.label(allow_single_file = True, mandatory = True),
        "libc": attr.label(allow_single_file = True, mandatory = True),
        "loader": attr.label(allow_single_file = True, mandatory = True),
        "localedef": attr.label(allow_single_file = True, mandatory = True),
        "locale_sources": attr.label(allow_files = True, mandatory = True),
        "tool": attr.label(executable = True, cfg = "exec", mandatory = True),
    },
    doc = "Generates the en_US.UTF-8 glibc locale archive from pinned locale sources.",
)
