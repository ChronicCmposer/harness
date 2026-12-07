def _unsupported_platform_impl(ctx):
    fail("//third_party/bazelisk:bazelisk is only pinned for linux, darwin, and windows on amd64/arm64 (v1.31.0); this host/target is unsupported. Add a platform-specific pin in third_party/bazelisk and wire it into MODULE.bazel before consuming bazelisk here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no bazelisk binary pin.",
)
