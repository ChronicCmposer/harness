def _unsupported_platform_impl(ctx):
    fail("//third_party/yq:yq is only pinned for linux/aarch64; this host/target is unsupported. See //third_party/yq:pin.json for the pinned version and add a platform-specific pin before consuming yq here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no yq binary pin.",
)
