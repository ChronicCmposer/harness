def _unsupported_platform_impl(ctx):
    fail("//third_party/direnv:direnv is only pinned for linux/aarch64 (2.37.1); this host/target is unsupported. Add a platform-specific pin before consuming direnv here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no direnv binary pin.",
)
