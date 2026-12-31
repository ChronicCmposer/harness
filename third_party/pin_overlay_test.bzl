load("@bazel_skylib//lib:unittest.bzl", "asserts", "unittest")
load(":pin_overlay.bzl", "parse_version_patch", "render_overlay")

def _render_overlay_test_impl(ctx):
    env = unittest.begin(ctx)

    rendered, problem = render_overlay(
        "pub mod __private{{version_patch}} {\n}\n",
        "1.0.230",
        "serde",
        "overlay",
        ["version_patch"],
    )
    asserts.equals(env, "", problem)
    asserts.equals(env, "pub mod __private230 {\n}\n", rendered)

    rendered, problem = render_overlay(
        "a {{version_patch}} b {{version_patch}}",
        "1.2.3-rc1",
        "crate",
        "overlay",
        ["version_patch"],
    )
    asserts.equals(env, "", problem)
    asserts.equals(env, "a 3 b 3", rendered)

    rendered, problem = render_overlay(
        "plain { struct Body { value: u8 } }",
        "1.0.0",
        "crate",
        "overlay",
    )
    asserts.equals(env, "", problem)
    asserts.equals(env, "plain { struct Body { value: u8 } }", rendered)

    rendered, problem = render_overlay(
        "pub mod __private {}",
        "1.0.230",
        "crate",
        "overlay",
        ["version_patch"],
    )
    asserts.equals(env, "", rendered)
    asserts.true(env, "missing required overlay token {{version_patch}}" in problem)

    rendered, problem = render_overlay("{{unclosed", "1.0.0", "crate", "overlay")
    asserts.equals(env, "", rendered)
    asserts.true(env, "malformed overlay token" in problem)

    rendered, problem = render_overlay("{{}}", "1.0.0", "crate", "overlay")
    asserts.equals(env, "", rendered)
    asserts.true(env, "malformed overlay token" in problem)

    rendered, problem = render_overlay("{{ version_patch }}", "1.0.0", "crate", "overlay")
    asserts.equals(env, "", rendered)
    asserts.true(env, "malformed overlay token" in problem)

    rendered, problem = render_overlay("{{other}}", "1.0.0", "crate", "overlay")
    asserts.equals(env, "", rendered)
    asserts.true(env, "unexpected overlay token {{other}}" in problem)

    rendered, problem = render_overlay(
        "{{version_patch}}",
        "1.0.0",
        "crate",
        "overlay",
        ["other"],
    )
    asserts.equals(env, "", rendered)
    asserts.true(env, "unsupported required overlay token" in problem)

    patch, problem = parse_version_patch("1.0", "crate")
    asserts.equals(env, "", patch)
    asserts.true(env, "no numeric patch component" in problem)

    patch, problem = parse_version_patch("1.0.beta", "crate")
    asserts.equals(env, "", patch)
    asserts.true(env, "non-numeric patch component" in problem)

    rendered, problem = render_overlay(
        "{{version_patch}}",
        "1.0.beta",
        "crate",
        "overlay",
        ["version_patch"],
    )
    asserts.equals(env, "", rendered)
    asserts.true(env, "non-numeric patch component" in problem)

    return unittest.end(env)

render_overlay_test = unittest.make(_render_overlay_test_impl)

def pin_overlay_test_suite(name):
    unittest.suite(name, render_overlay_test)
