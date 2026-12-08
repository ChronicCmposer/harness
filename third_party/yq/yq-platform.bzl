def _unsupported_platform_impl(ctx):
    fail("//third_party/yq:yq is only pinned for linux/aarch64 (v4.54.3); this host/target is unsupported. Add a platform-specific pin before consuming yq here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no yq binary pin.",
)
