_PIN = Label("//third_party/bun:pin.json")

def _bun_version_smoke_impl(ctx):
    bun = ctx.toolchains["//third_party/bun:toolchain_type"].bun
    pin = ctx.file.pin
    out = ctx.actions.declare_file(ctx.label.name + ".txt")
    script = (
        "const pin = JSON.parse(await Bun.file(process.argv[2]).text());" +
        "const probe = Bun.spawnSync([process.execPath, \"--version\"], { stdout: \"pipe\", stderr: \"pipe\" });" +
        "const version = new TextDecoder().decode(probe.stdout).trim();" +
        "if (probe.exitCode !== 0 || version !== pin.version) {" +
        "  console.error(\"unexpected bun --version output: \" + version + \", want \" + pin.version);" +
        "  process.exit(1);" +
        "}" +
        "await Bun.write(process.argv[1], version + \"\\n\");"
    )
    ctx.actions.run(
        executable = bun,
        arguments = [
            "-e",
            script,
            out.path,
            pin.path,
        ],
        inputs = [bun, pin],
        outputs = [out],
        env = {
            "HOME": "/nonexistent",
            "PATH": "/nonexistent",
        },
        mnemonic = "BunVersionSmoke",
        progress_message = "Running pinned Bun --version smoke check",
        use_default_shell_env = False,
    )
    return [DefaultInfo(files = depset([out]))]

bun_version_smoke = rule(
    implementation = _bun_version_smoke_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
    },
    toolchains = ["//third_party/bun:toolchain_type"],
    doc = "Runs the toolchain-resolved Bun binary with --version in the sandbox and asserts the pinned version.",
)
