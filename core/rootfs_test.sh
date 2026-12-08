#!/usr/bin/env bash
# Verifies that rootfs_base carries the Git frontend, its HTTPS remote helper
# (and https alias), the CA configuration, and the installed templates.
set -euo pipefail

tar_file="$1"

listing="$(tar tvf "$tar_file")"

require_entry() {
    local path="$1"
    if ! grep -Eq "^[^ ]+ .* ${path}$" <<<"$listing"; then
        echo "missing rootfs entry: ${path}" >&2
        exit 1
    fi
}

require_entry "bin/git"
require_entry "bin/git-remote-http"
require_entry "bin/jq"
require_entry "bin/yq"
require_entry "bin/file"
require_entry "bin/ssh"
require_entry "bin/scp"
require_entry "bin/sftp"
require_entry "bin/ssh-add"
require_entry "bin/ssh-agent"
require_entry "bin/ssh-keygen"
require_entry "bin/ssh-keyscan"
require_entry "usr/share/misc/magic.mgc"
require_entry "share/git-core/templates/description"
require_entry "share/git-core/templates/info/exclude"
require_entry "share/git-core/templates/hooks/pre-commit.sample"
require_entry "etc/gitconfig"

require_mode() {
    local mode="$1" path="$2"
    if ! grep -Eq "^${mode} .* ${path}$" <<<"$listing"; then
        echo "${path} must have mode ${mode}" >&2
        exit 1
    fi
}

require_mode "-r-xr-xr-x" "bin/jq"
require_mode "-r-xr-xr-x" "bin/yq"
require_mode "-r-xr-xr-x" "bin/file"
require_mode "-rw-r--r--" "usr/share/misc/magic.mgc"

if ! grep -F "bin/git-remote-https -> /bin/git-remote-http" <<<"$listing" >/dev/null; then
    echo "bin/git-remote-https must be a symlink to /bin/git-remote-http" >&2
    exit 1
fi

if ! grep -Eq "^-rwxr-xr-x .* share/git-core/templates/hooks/pre-commit\.sample$" <<<"$listing"; then
    echo "template hook samples must be executable" >&2
    exit 1
fi

if ! grep -Eq "^-rw-r--r-- .* share/git-core/templates/info/exclude$" <<<"$listing"; then
    echo "template data files must not be executable" >&2
    exit 1
fi

gitconfig="$(tar xOf "$tar_file" etc/gitconfig)"
if ! grep -F "sslCAInfo = /etc/ssl/certs/ca-certificates.crt" <<<"$gitconfig" >/dev/null; then
    echo "etc/gitconfig must point libcurl at the shipped CA bundle" >&2
    exit 1
fi

# OpenSSH client checks: run -V, confirm static linkage, and confirm scp/sftp
# were compiled to invoke /bin/ssh.
openssh_dir="$(mktemp -d)"
trap 'rm -rf "$openssh_dir"' EXIT
tar xf "$tar_file" -C "$openssh_dir" \
    bin/ssh bin/scp bin/sftp bin/ssh-add bin/ssh-agent bin/ssh-keygen bin/ssh-keyscan

ssh_version="$("$openssh_dir/bin/ssh" -V 2>&1)"
if ! grep -F "OpenSSH_10.6p2" <<<"$ssh_version" >/dev/null; then
    echo "bin/ssh -V did not report OpenSSH_10.6p2: $ssh_version" >&2
    exit 1
fi

for binary in ssh scp sftp ssh-add ssh-agent ssh-keygen ssh-keyscan; do
    if ! file "$openssh_dir/bin/$binary" | grep -F "statically linked" >/dev/null; then
        echo "bin/$binary must be statically linked" >&2
        exit 1
    fi
    # Cross-check the ELF interpreter program header when readelf is present;
    # a static executable has no PT_INTERP. (file is the primary check because
    # some sandboxes provide a restricted ldd.)
    if command -v readelf >/dev/null 2>&1; then
        if readelf -l "$openssh_dir/bin/$binary" | grep -q 'INTERP'; then
            echo "bin/$binary must not have a dynamic interpreter" >&2
            exit 1
        fi
    fi
done

for binary in scp sftp; do
    if ! grep -aq -- "/bin/ssh" "$openssh_dir/bin/$binary"; then
        echo "bin/$binary must resolve the ssh program at /bin/ssh" >&2
        exit 1
    fi
done
