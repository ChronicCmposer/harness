def _unsupported_platform_impl(ctx):
    fail("//third_party/glibc-userland:runtime is only pinned for linux/aarch64 (Debian bookworm arm64); this host/target is unsupported. Add a platform-specific pin before consuming the glibc userland here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no glibc userland pin.",
)
