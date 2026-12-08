# Agent notes

## Build policy

The project is Bazel-only (bzlmod). The canonical verification commands are:

```build-policy
[verify]
build = "bazel build //..."
test = "bazel test //third_party/..."
verify = "./tools/verify.sh"
```

Do not add a `WORKSPACE` file. Load every rule symbol explicitly from its module.
