# openssh-client

Source-vendored OpenSSH client, built statically against the repository's
hermetic musl toolchain. This package ships exactly seven binaries:

- `ssh`
- `scp`
- `sftp`
- `ssh-add`
- `ssh-agent`
- `ssh-keygen`
- `ssh-keyscan`

It deliberately does **not** ship `sshd`, `sshd-session`, `sshd-auth`,
`sftp-server`, `ssh-keysign`, `ssh-pkcs11-helper`, or `ssh-sk-helper`.

## Pin

| Field | Value |
| --- | --- |
| Version | OpenSSH 10.7p1 (portable) |
| Upstream | https://cdn.openbsd.org/pub/OpenBSD/OpenSSH/portable/openssh-10.7p1.tar.gz |
| sha256 | `16f91007ae0b9730bafaa2d5f2ecf085e03e815d2c4283c325b4bb20d12460` |
| owner/repo | `openssh/openssh-portable` |
| strip prefix | `openssh-10.7p1` |

The upstream `openssh-10.7p1.tar.gz` and `openssh-10.7p2.tar.gz` assets
are byte-identical and their `version.h` sets `SSH_PORTABLE` to `p2`, so
the built client reports `OpenSSH_10.7p2`.

`pin.json` is the single source of truth. `openssh-client-module-extension.bzl`
downloads the tarball, verifies the sha256, strips the top-level directory,
installs the committed overlay, and generates the external repository's
`BUILD.bazel` from code.

## Build approach

The generated external BUILD compiles the pinned translation units directly
into a static `cc_library` (`openssh_lib`, with a private `openssh_compat`
helper library for the openbsd-compat objects) and links one static
`cc_binary` per client program. No `configure`, `make`, generated rule, or
prebuilt archive runs at build time. The source lists are explicit object-group
expansions from the upstream `Makefile.in` (`LIBSSH_OBJS`) and
`openbsd-compat/Makefile.in` (`OPENBSD`, `COMPAT`, `PORTS`), not broad globs.

Both libraries depend on `@openssl//:openssl` and `@zlib//:zlib`, so the pinned
OpenSSL 4.1.1 and zlib 1.4 archives are linked statically. The compat include
directory is kept on the private library so `openbsd-compat/fnmatch.h` cannot
shadow the musl `<fnmatch.h>` used by `scp`. `ssh` and
`ssh-keygen` were configured with PKCS#11 and FIDO/security-key support disabled
(`--disable-pkcs11 --disable-security-key`), so `ssh-pkcs11.c`,
`ssh-pkcs11-client.c`, and `ssh-sk-client.c` compile to their stubs.

`_PATH_SSH_PROGRAM` is compiled as `"/bin/ssh"` so `scp` and `sftp` invoke the
in-image ssh binary. `SSHDIR` is `/etc/ssh`. `ssh_config` and `known_hosts` are
not shipped.

## Overlay provenance

The overlay contains the artifacts that upstream `./configure` generates for
this exact configuration:

```
config.h
openbsd-compat/include/glob.h
openbsd-compat/include/netgroup.h
openbsd-compat/include/nlist.h
openbsd-compat/include/sys/queue.h
openbsd-compat/include/sys/tree.h
openbsd-compat/include/util.h
```

They were produced once, out of tree, on an `aarch64` host with the repository's
hermetic toolchain:

- clang 23.1.8 (`llvm++llvm_toolchain_minimal+llvm-toolchain-minimal-linux-arm64`)
- musl 1.2.6 (`llvm++musl+musl_libc`)
- Linux kernel headers 6.16.12
- target triple `aarch64-linux-musl`

The toolchain flags were the same as the Bazel toolchain's: `-target
aarch64-linux-musl --sysroot=/dev/null -nostdlibinc -isystem <kernel-headers>
-isystem <musl-includes> -static -fuse-ld=lld -rtlib=compiler-rt
-resource-dir=<clang-resource-dir> -B<crt-objects> -L<musl-libs>`.

Configure invocation:

```
./configure \
  --host=aarch64-linux-musl --build=aarch64-linux-gnu \
  --prefix=/usr --sysconfdir=/etc/ssh \
  --with-ssl-dir=<static-openssl-4.1.1-prefix> \
  --with-zlib=<static-zlib-1.4-prefix> \
  --without-pam --without-selinux --without-kerberos5 --without-audit \
  --without-libedit --without-security-key-builtin \
  --disable-security-key --disable-pkcs11 \
  --disable-utmp --disable-wtmp --disable-lastlog \
  --without-pie --disable-strip
```

`config.h` confirms `HAVE_ARC4RANDOM` is undefined for this musl target. No
source patches were required. `overlay.sha256` records the per-file checksum of
every committed overlay file; verify with:

```
(cd third_party/openssh-client/overlay && sha256sum -c ../overlay.sha256)
```

## Unsupported features

The following are intentionally disabled or not shipped:

- **PKCS#11** (`--disable-pkcs11`): no smartcard/PKCS#11 provider support and no
  `ssh-pkcs11-helper`.
- **FIDO/U2F security keys** (`--disable-security-key`): no `sk-*` hardware
  authenticator support and no `ssh-sk-helper`.
- **Host-based authentication**: the client-side host-based auth path is not
  shipped, because `sshd` and `ssh-keysign` are not shipped.
- **Server components**: no `sshd`, `sshd-session`, `sshd-auth`, or
  `sftp-server`.

## License

Upstream OpenSSH is shipped under its BSD-style licence. See `LICENSE`, copied
verbatim from the release tarball's `LICENCE`.
