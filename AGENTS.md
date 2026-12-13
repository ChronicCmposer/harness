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

`//core:opencode_image_test` composes the real image layers and runs them under
`bwrap`, so it needs `bwrap` plus unprivileged user namespaces on a linux/aarch64
host. When validating host state, run CI with `--nocache_test_results` so a
cached pass cannot mask a broken host.
