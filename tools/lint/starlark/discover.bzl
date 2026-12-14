"""Repository rule that discovers Starlark files and materializes a lint map.

The generated repository is self-contained: each discovered file is copied in
rather than symlinked, so the repository is relocatable and has no absolute
paths into the user's workspace.

Because the result depends on the workspace tree, the rule declares those
inputs explicitly: each discovered file is watched for content changes and
each visited directory is read with ``readdir(watch = "yes")`` so added,
removed, and renamed files invalidate the repository. This keeps discovery
fresh without a manual ``bazel sync`` while avoiding a ``watch_tree`` of the
workspace root, which would also traverse output symlinks such as
``bazel-out``. The repository is therefore not marked reproducible.
"""

def _impl(rctx):
    root = rctx.workspace_root
    root_s = str(root)
    found = []
    seen = {}
    dirs = [root]
    for _ in range(200):
        if not dirs:
            break
        nxt = []
        for p in dirs:
            for c in p.readdir(watch = "yes"):
                n = c.basename
                if n.startswith("bazel-") or n.startswith(".") or n == "node_modules":
                    continue
                s = str(c)
                if s in seen:
                    continue
                seen[s] = True
                if c.is_dir:
                    nxt.append(c)
                elif n == "MODULE.bazel" or n == "BUILD.bazel" or n.endswith(".bzl"):
                    found.append(s)
        dirs = nxt
    rels = [s[len(root_s) + 1:] for s in sorted(found)]
    map_lines = ["FILES = ["]
    exports = []
    for i, rel in enumerate(rels):
        flat = "files/f" + str(i)
        source = root_s + "/" + rel
        rctx.watch(source)
        rctx.file(flat, rctx.read(source))
        map_lines.append('    struct(path = "%s", label = Label("//:%s")),' % (rel, flat))
        exports.append('    "%s",' % flat)
    map_lines.append("]")
    rctx.file("map.bzl", "\n".join(map_lines) + "\n")
    rctx.file("BUILD.bazel", "exports_files([\n" + "\n".join(exports) + "\n])\n")
    return rctx.repo_metadata()

starlark_files_repo = repository_rule(implementation = _impl)
