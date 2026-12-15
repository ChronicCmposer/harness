# Agent notes

## Build policy

The project is Bazel-only (bzlmod). The canonical verification commands are:

```build-policy
[verify]
build = "bazel build //..."
test = "bazel test //third_party/... //core/... //tools/..."
verify = "bazel run //tools:verify"
```

Do not add a `WORKSPACE` file. Load every rule symbol explicitly from its module.

`//core:opencode_image_test` and `//core:opencode_mount_test` compose the real
image layers (the mount test also stages and mounts plugins/config) and run
them under `bwrap`, so they need `bwrap` plus unprivileged user namespaces on a
linux/aarch64 host. When validating host state, run CI with `--nocache_test_results` so a
cached pass cannot mask a broken host.
