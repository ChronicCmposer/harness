def _unsupported_platform_impl(ctx):
    fail("//third_party/gh:gh is only pinned for linux/aarch64 (v2.108.0); this host/target is unsupported. Add a platform-specific pin before consuming gh here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no gh binary pin.",
)
