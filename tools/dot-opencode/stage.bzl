load("@rules_go//go:def.bzl", "go_binary")

def opencode_stage(name, entries, embed, visibility = None):
    args = []
    targets = []
    for destination in sorted(entries.keys()):
        target = entries[destination]
        args.append("--entry=%s=%s" % (destination, "$(execpath %s)" % target))
        targets.append(target)
    go_binary(
        name = name,
        args = args,
        data = targets,
        embed = [embed],
        pure = "on",
        visibility = visibility,
    )
