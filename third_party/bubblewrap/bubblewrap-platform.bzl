def _unsupported_platform_impl(ctx):
    fail("//third_party/bubblewrap:runtime is only pinned for linux/aarch64 (see third_party/bubblewrap/pin.json); this host/target is unsupported. Add a platform-specific pin before consuming bubblewrap here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no bubblewrap runtime pin.",
)
