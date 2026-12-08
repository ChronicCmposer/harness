#!/usr/bin/env bash
# Verifies that the rootfs BusyBox applet table and the /bin/<applet> symlinks
# come from the same canonical APPLETS data: busybox --list must equal the tar's
# bin/<applet> -> /bin/busybox symlink set, with 404 applets and no sh applet.
set -euo pipefail

tar_file="$1"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

tar xf "$tar_file" -C "$work" bin/busybox
chmod +x "$work/bin/busybox"
"$work/bin/busybox" --list >"$work/applets.list"

listing="$(tar tvf "$tar_file")"
printf '%s\n' "$listing" |
    sed -n 's|^.* bin/\([^ ]*\) -> /bin/busybox$|\1|p' |
    sort >"$work/symlinks.list"

applet_count="$(wc -l <"$work/applets.list" | tr -d ' ')"
symlink_count="$(wc -l <"$work/symlinks.list" | tr -d ' ')"
if [ "$applet_count" -ne 404 ]; then
    echo "busybox --list must contain 404 applets, got $applet_count" >&2
    exit 1
fi
if [ "$symlink_count" -ne 404 ]; then
    echo "rootfs must contain 404 bin/<applet> -> /bin/busybox symlinks, got $symlink_count" >&2
    exit 1
fi
if grep -qx 'sh' "$work/applets.list"; then
    echo "busybox --list must not contain sh" >&2
    exit 1
fi
if grep -qx 'sh' "$work/symlinks.list"; then
    echo "bin/sh must not point at busybox" >&2
    exit 1
fi

if ! diff -u "$work/applets.list" "$work/symlinks.list"; then
    echo "busybox --list and rootfs busybox symlinks differ" >&2
    exit 1
fi

if ! grep -F 'bin/sh -> /bin/bash' <<<"$listing" >/dev/null; then
    echo "bin/sh must be a symlink to /bin/bash" >&2
    exit 1
fi
if ! grep -F 'bin/git-remote-https -> /bin/git-remote-http' <<<"$listing" >/dev/null; then
    echo "bin/git-remote-https must be a symlink to /bin/git-remote-http" >&2
    exit 1
fi
