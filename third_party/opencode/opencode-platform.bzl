def _unsupported_platform_impl(ctx):
    fail("//third_party/opencode:opencode is only pinned for linux/aarch64 (v2.4.5); this host/target is unsupported. Add a platform-specific pin before consuming opencode here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no opencode binary pin.",
)
