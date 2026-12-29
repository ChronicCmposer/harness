def _unsupported_platform_impl(ctx):
    fail("//third_party/nativelink:nativelink is only pinned for linux/aarch64 (v1.10.3); this host/target is unsupported. Add a platform-specific pin before consuming nativelink here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no nativelink binary pin.",
)
