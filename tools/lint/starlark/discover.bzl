"""Repository rule that discovers Starlark files and materializes a lint map."""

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
            for c in p.readdir():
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
        rctx.symlink(root_s + "/" + rel, flat)
        map_lines.append('    struct(path = "%s", label = Label("//:%s")),' % (rel, flat))
        exports.append('    "%s",' % flat)
    map_lines.append("]")
    rctx.file("map.bzl", "\n".join(map_lines) + "\n")
    rctx.file("BUILD.bazel", "exports_files([\n" + "\n".join(exports) + "\n])\n")
    return rctx.repo_metadata(reproducible = True)

starlark_files_repo = repository_rule(implementation = _impl)
