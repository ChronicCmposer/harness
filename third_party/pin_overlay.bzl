_ALLOWED_TOKENS = ["version_patch"]

def parse_version_patch(version, crate_name):
    parts = version.split(".")
    if len(parts) < 3:
        return "", "crate %r version %r has no numeric patch component" % (crate_name, version)
    patch = parts[2]
    for sep in ["-", "+"]:
        if sep in patch:
            patch = patch.split(sep)[0]
    if not patch.isdigit():
        return "", "crate %r version %r has a non-numeric patch component %r" % (crate_name, version, patch)
    return patch, ""

def _is_token_name(name):
    if name == "":
        return False
    for ch in name.elems():
        if ch not in "abcdefghijklmnopqrstuvwxyz0123456789_":
            return False
    return True

def render_overlay(content, version, crate_name, label, required_tokens = []):
    for token in required_tokens:
        if token not in _ALLOWED_TOKENS:
            return "", "%s: unsupported required overlay token %r" % (label, token)
        if "{{%s}}" % token not in content:
            return "", "%s: missing required overlay token {{%s}}" % (label, token)
    patch = ""
    if "{{version_patch}}" in content:
        patch, problem = parse_version_patch(version, crate_name)
        if problem != "":
            return "", "%s: %s" % (label, problem)
    rendered = ""
    index = 0
    for _ in range(content.count("{{") + 1):
        open_index = content.find("{{", index)
        if open_index < 0:
            rendered += content[index:]
            return rendered, ""
        close_index = content.find("}}", open_index + 2)
        if close_index < 0:
            return "", "%s: malformed overlay token: unclosed '{{' at offset %d" % (label, open_index)
        token = content[open_index + 2:close_index]
        if not _is_token_name(token):
            return "", "%s: malformed overlay token {{%s}} at offset %d" % (label, token, open_index)
        if token not in _ALLOWED_TOKENS:
            return "", "%s: unexpected overlay token {{%s}} at offset %d" % (label, token, open_index)
        rendered += content[index:open_index]
        if token == "version_patch":
            rendered += patch
        index = close_index + 2
    rendered += content[index:]
    return rendered, ""
