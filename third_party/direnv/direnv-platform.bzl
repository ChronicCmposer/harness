def _unsupported_platform_impl(ctx):
    fail("//third_party/direnv:direnv is only pinned for linux/aarch64; this host/target is unsupported. See //third_party/direnv:pin.json for the pinned version and add a platform-specific pin before consuming direnv here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no direnv binary pin.",
)
