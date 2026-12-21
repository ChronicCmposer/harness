def _glibc_transition_impl(settings, attr):
    return {"//command_line_option:platforms": ["//platforms:linux_aarch64_gnu_2_36"]}

_glibc_transition = transition(
    implementation = _glibc_transition_impl,
    inputs = [],
    outputs = ["//command_line_option:platforms"],
)

def _zlib_shared_impl(ctx):
    return [DefaultInfo(files = ctx.attr.shared[0][DefaultInfo].files)]

zlib_shared = rule(
    implementation = _zlib_shared_impl,
    attrs = {
        "shared": attr.label(
            mandatory = True,
            providers = [DefaultInfo],
            cfg = _glibc_transition,
        ),
    },
)
