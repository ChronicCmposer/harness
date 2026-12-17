def _unsupported_platform_impl(ctx):
    fail("//third_party/cpython:interpreter and the other retained CPython runtime aliases are only pinned for linux/aarch64 (CPython 3.15.2+20261201); this host/target is unsupported. Add a platform-specific pin before consuming cpython here.")

unsupported_platform = rule(
    implementation = _unsupported_platform_impl,
    doc = "Fails at analysis time on platforms with no cpython binary distribution pin.",
)
