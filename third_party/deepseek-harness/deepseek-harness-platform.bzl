def _unsupported_platform_impl(ctx):
    fail("//third_party/deepseek-harness:deepseek-harness is only pinned for linux/aarch64 (0.2.3-alpha.3) and the wheel is glibc/manylinux_2_28 only; musl (e.g. Alpine) is unsupported even on aarch64. Add a platform-specific pin before consuming deepseek-harness here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no deepseek-harness binary pin.",
)
