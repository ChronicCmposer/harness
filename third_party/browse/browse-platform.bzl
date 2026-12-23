def _unsupported_platform_impl(ctx):
    fail("//third_party/browse:browse is only pinned for linux/aarch64 (v0.5.1); this host/target is unsupported. Add a platform-specific pin before consuming browse here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no browse binary pin.",
)
