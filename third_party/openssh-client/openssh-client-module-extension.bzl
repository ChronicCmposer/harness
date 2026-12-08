"""Module extension for the pinned OpenSSH portable source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only flag, and strip_prefix. The extension downloads the
pinned OpenSSH release tarball, strips its top-level directory, installs the
committed overlay files (the configure-generated config.h and openbsd-compat
include shims) at their upstream relative paths, and generates the external
repo's BUILD.bazel from code.

Consumers wire this into MODULE.bazel:

       openssh_client = use_extension(
           "//third_party/openssh-client:openssh-client-module-extension.bzl",
           "openssh_client",
       )
       openssh_client.archive(name = "openssh_client")
       use_repo(openssh_client, "openssh_client")

Consumers then depend on //third_party/openssh-client:ssh (and the other six
public aliases), whose actuals are @openssh_client//:ssh, etc.

Build approach: the generated BUILD compiles the pinned libssh translation
units into a static `cc_library` (openssh_lib) backed by a private
`openssh_compat` helper library for the openbsd-compat objects, plus one static
`cc_binary` per client program. There is no build-time configure, make,
generated rule, or prebuilt archive. The overlay's config.h was produced
once, out of tree, by running upstream ./configure under the repo's hermetic
musl 1.2.6 toolchain; see README.md for the exact invocation and provenance.

The source lists are explicit. _LIBSSH_SRCS mirrors the LIBSSH_OBJS expansion
in the upstream Makefile.in (lines 80-114); _COMPAT_SRCS mirrors the OPENBSD,
COMPAT, and PORTS object groups in openbsd-compat/Makefile.in; each program's
list mirrors its *_OBJS variable (Makefile.in lines 117-174). No broad glob is
used for the openbsd-compat sources.
"""

_PIN = Label("//third_party/openssh-client:pin.json")
_HEX_DIGITS = "0123456789abcdef"

# Committed configure-generated files, installed at these paths relative to
# overlay/. config.h is the primary artifact; the openbsd-compat/include shims
# are the empty/replacement headers configure emits for this musl target.
_OVERLAY_FILES = [
    "config.h",
    "openbsd-compat/include/glob.h",
    "openbsd-compat/include/netgroup.h",
    "openbsd-compat/include/nlist.h",
    "openbsd-compat/include/sys/queue.h",
    "openbsd-compat/include/sys/tree.h",
    "openbsd-compat/include/util.h",
]

def _child_path(root, relative):
    result = root
    for component in relative.split("/"):
        result = result.get_child(component)
    return result

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/openssh-client/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/openssh-client/pin.json: field %r must be a string" % field)
    return value

def _is_lower_hex(value):
    if value == "":
        return False
    for ch in value.elems():
        if ch not in _HEX_DIGITS:
            return False
    return True

def _parse_pin(ctx):
    pin = json.decode(ctx.read(ctx.attr.pin))

    for field in ["name", "version", "upstream", "sha256", "owner_repo", "asset"]:
        _require(pin, field)

    source_only = pin.get("source_only", False)
    if type(source_only) != "bool":
        fail("third_party/openssh-client/pin.json: source_only must be a boolean")
    if source_only and "binary" in pin:
        fail("third_party/openssh-client/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/openssh-client/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/openssh-client/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/openssh-client/pin.json: sha256 %r is not lowercase hex" % sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/openssh-client/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/openssh-client/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/openssh-client/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/openssh-client/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/openssh-client/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file():
    # Static string. srcs are explicit object-group expansions, not globs, so
    # the generated BUILD compiles exactly the upstream translation units for
    # this configuration. The overlay installs config.h and the
    # openbsd-compat/include shims before analysis.
    return """load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

_SUPPORTED = [
    "@platforms//os:linux",
    "@platforms//cpu:aarch64",
]

# Compile-time configuration. HAVE_CONFIG_H selects the overlay config.h;
# the feature-test macros and sysconfdir/path defines mirror what configure's
# generated Makefile passed for this target. _PATH_SSH_PROGRAM is pinned to
# /bin/ssh so scp and sftp resolve the in-image ssh binary.
_COMMON_COPTS = [
    "-DHAVE_CONFIG_H",
    "-D_XOPEN_SOURCE=600",
    "-D_BSD_SOURCE",
    "-D_DEFAULT_SOURCE",
    "-D_GNU_SOURCE",
    '-DSSHDIR=\\\\\\"/etc/ssh\\\\\\"',
    '-D_PATH_SSH_PROGRAM=\\\\\\"/bin/ssh\\\\\\"',
]

# Shared package-relative include roots. The compat library adds
# "openbsd-compat" itself (see below) so the openbsd-compat fallback headers do
# not propagate to program compiles.
_LIB_INCLUDES = [
    ".",
    "openbsd-compat/include",
]

_PROGRAM_INCLUDES = [
    ".",
    "openbsd-compat/include",
]

# Upstream Makefile.in LIBSSH_OBJS expansion (lines 80-114): libssh.a members.
_LIBSSH_SRCS = [
    "addr.c",
    "addrmatch.c",
    "atomicio.c",
    "authfd.c",
    "authfile.c",
    "bitmap.c",
    "canohost.c",
    "chacha.c",
    "channels.c",
    "cipher-aes.c",
    "cipher-aesctr.c",
    "cipher.c",
    "cipher-chachapoly.c",
    "cipher-chachapoly-libcrypto.c",
    "cleanup.c",
    "compat.c",
    "dh.c",
    "digest-libc.c",
    "digest-openssl.c",
    "dispatch.c",
    "dns.c",
    "ed25519.c",
    "ed25519-openssl.c",
    "entropy.c",
    "fatal.c",
    "gss-genr.c",
    "hmac.c",
    "hostfile.c",
    "kex.c",
    "kexc25519.c",
    "kexdh.c",
    "kexecdh.c",
    "kexgen.c",
    "kexgex.c",
    "kexgexc.c",
    "kexgexs.c",
    "kexmlkem768ecdh.c",
    "kexmlkem768x25519.c",
    "kex-names.c",
    "kexsntrup761x25519.c",
    "krl.c",
    "libcrux-mlkem-mldsa.c",
    "log.c",
    "mac.c",
    "match.c",
    "misc-agent.c",
    "misc.c",
    "moduli.c",
    "monitor_fdpass.c",
    "msg.c",
    "nchan.c",
    "packet.c",
    "platform-misc.c",
    "platform-pledge.c",
    "platform-tracing.c",
    "poly1305.c",
    "readpass.c",
    "rijndael.c",
    "sftp-realpath.c",
    "smult_curve25519_ref.c",
    "sntrup761.c",
    "ssh_api.c",
    "sshbuf.c",
    "sshbuf-getput-basic.c",
    "sshbuf-getput-crypto.c",
    "sshbuf-io.c",
    "sshbuf-misc.c",
    "ssh-ecdsa.c",
    "ssh-ecdsa-sk.c",
    "ssh-ed25519.c",
    "ssh-ed25519-sk.c",
    "ssherr.c",
    "ssherr-libcrypto.c",
    "sshkey.c",
    "ssh-mldsa-eddsa.c",
    "ssh-rsa.c",
    "ttymodes.c",
    "umac128.c",
    "umac.c",
    "utf8.c",
    "xmalloc.c",
]

# Upstream openbsd-compat/Makefile.in OPENBSD + COMPAT + PORTS object groups
# (libopenbsd-compat.a). Listed explicitly; not globbed.
_COMPAT_SRCS = [
    "openbsd-compat/arc4random.c",
    "openbsd-compat/arc4random_uniform.c",
    "openbsd-compat/base64.c",
    "openbsd-compat/basename.c",
    "openbsd-compat/bcrypt_pbkdf.c",
    "openbsd-compat/bindresvport.c",
    "openbsd-compat/blowfish.c",
    "openbsd-compat/bsd-asprintf.c",
    "openbsd-compat/bsd-closefrom.c",
    "openbsd-compat/bsd-cygwin_util.c",
    "openbsd-compat/bsd-err.c",
    "openbsd-compat/bsd-flock.c",
    "openbsd-compat/bsd-getentropy.c",
    "openbsd-compat/bsd-getline.c",
    "openbsd-compat/bsd-getpagesize.c",
    "openbsd-compat/bsd-getpeereid.c",
    "openbsd-compat/bsd-malloc.c",
    "openbsd-compat/bsd-misc.c",
    "openbsd-compat/bsd-nextstep.c",
    "openbsd-compat/bsd-openpty.c",
    "openbsd-compat/bsd-poll.c",
    "openbsd-compat/bsd-pselect.c",
    "openbsd-compat/bsd-setres_id.c",
    "openbsd-compat/bsd-signal.c",
    "openbsd-compat/bsd-snprintf.c",
    "openbsd-compat/bsd-statvfs.c",
    "openbsd-compat/bsd-timegm.c",
    "openbsd-compat/bsd-waitpid.c",
    "openbsd-compat/daemon.c",
    "openbsd-compat/dirname.c",
    "openbsd-compat/explicit_bzero.c",
    "openbsd-compat/fake-rfc2553.c",
    "openbsd-compat/fmt_scaled.c",
    "openbsd-compat/fnmatch.c",
    "openbsd-compat/freezero.c",
    "openbsd-compat/getcwd.c",
    "openbsd-compat/getgrouplist.c",
    "openbsd-compat/getopt_long.c",
    "openbsd-compat/getrrsetbyname.c",
    "openbsd-compat/getrrsetbyname-ldns.c",
    "openbsd-compat/glob.c",
    "openbsd-compat/inet_aton.c",
    "openbsd-compat/inet_ntoa.c",
    "openbsd-compat/inet_ntop.c",
    "openbsd-compat/kludge-fd_set.c",
    "openbsd-compat/libressl-api-compat.c",
    "openbsd-compat/md5.c",
    "openbsd-compat/memmem.c",
    "openbsd-compat/mktemp.c",
    "openbsd-compat/openssl-compat.c",
    "openbsd-compat/port-aix.c",
    "openbsd-compat/port-irix.c",
    "openbsd-compat/port-linux.c",
    "openbsd-compat/port-linux-selinux.c",
    "openbsd-compat/port-net.c",
    "openbsd-compat/port-prngd.c",
    "openbsd-compat/port-solaris.c",
    "openbsd-compat/port-uw.c",
    "openbsd-compat/pwcache.c",
    "openbsd-compat/readpassphrase.c",
    "openbsd-compat/reallocarray.c",
    "openbsd-compat/recallocarray.c",
    "openbsd-compat/rresvport.c",
    "openbsd-compat/setenv.c",
    "openbsd-compat/setproctitle.c",
    "openbsd-compat/sha1.c",
    "openbsd-compat/sha2.c",
    "openbsd-compat/sigact.c",
    "openbsd-compat/strcasestr.c",
    "openbsd-compat/strlcat.c",
    "openbsd-compat/strlcpy.c",
    "openbsd-compat/strmode.c",
    "openbsd-compat/strndup.c",
    "openbsd-compat/strnlen.c",
    "openbsd-compat/strptime.c",
    "openbsd-compat/strsep.c",
    "openbsd-compat/strtoll.c",
    "openbsd-compat/strtonum.c",
    "openbsd-compat/strtoul.c",
    "openbsd-compat/strtoull.c",
    "openbsd-compat/timingsafe_bcmp.c",
    "openbsd-compat/vis.c",
    "openbsd-compat/xcrypt.c",
]

# Upstream Makefile.in SSHOBJS (lines 117-118); ssh-sk-client.c is the
# disabled-security-key stub.
_SSH_SRCS = [
    "ssh.c",
    "readconf.c",
    "clientloop.c",
    "sshtty.c",
    "sshconnect.c",
    "sshconnect2.c",
    "mux.c",
    "ssh-pkcs11.c",
    "ssh-sk-client.c",
]

# Makefile.in SCP_OBJS and SFTP_CLIENT_OBJS (lines 152-156).
_SCP_SRCS = [
    "scp.c",
    "progressmeter.c",
    "sftp-common.c",
    "sftp-client.c",
    "sftp-glob.c",
    "ssherr-nolibcrypto.c",
]

# Makefile.in SFTP_OBJS (line 174).
_SFTP_SRCS = [
    "sftp.c",
    "sftp-usergroup.c",
    "progressmeter.c",
    "sftp-common.c",
    "sftp-client.c",
    "sftp-glob.c",
    "ssherr-nolibcrypto.c",
]

# Makefile.in SSHADD_OBJS (line 158); ssh-pkcs11-client.c and ssh-sk-client.c
# are the disabled-PKCS#11 / disabled-security-key stubs.
_SSH_ADD_SRCS = [
    "ssh-add.c",
    "ssh-pkcs11-client.c",
    "ssh-sk-client.c",
]

# Makefile.in SSHAGENT_OBJS (line 160).
_SSH_AGENT_SRCS = [
    "ssh-agent.c",
    "ssh-pkcs11-client.c",
    "ssh-sk-client.c",
]

# Makefile.in SSHKEYGEN_OBJS (line 162).
_SSH_KEYGEN_SRCS = [
    "ssh-keygen.c",
    "sshsig.c",
    "ssh-pkcs11.c",
    "ssh-sk-client.c",
]

# Makefile.in SSHKEYSCAN_OBJS (line 170).
_SSH_KEYSCAN_SRCS = [
    "ssh-keyscan.c",
    "ssh-pkcs11-client.c",
    "ssh-sk-client.c",
]

# The openbsd-compat translation units need their own directory on the
# include path so they can angle-include <vis.h>, <blf.h>, <getopt.h>, and
# <readpassphrase.h>. Keeping that path in this private library's `includes`
# (and using implementation_deps) stops it from propagating to program
# compiles, where openbsd-compat/fnmatch.h would shadow the musl <fnmatch.h>
# that scp.c relies on.
cc_library(
    name = "openssh_compat",
    srcs = _COMPAT_SRCS,
    hdrs = glob(
        [
            "*.h",
            "openbsd-compat/**/*.h",
        ],
        exclude = ["regress/**"],
    ),
    includes = _LIB_INCLUDES + ["openbsd-compat"],
    copts = _COMMON_COPTS,
    linkstatic = True,
    deps = [
        "@openssl//:openssl",
        "@zlib//:zlib",
    ],
    target_compatible_with = _SUPPORTED,
)

cc_library(
    name = "openssh_lib",
    srcs = _LIBSSH_SRCS,
    hdrs = glob(
        [
            "*.h",
            "openbsd-compat/**/*.h",
        ],
        exclude = ["regress/**"],
    ),
    # umac128.c textually includes umac.c; list it here so it is an input to
    # the umac128 compile action without changing the upstream source.
    textual_hdrs = ["umac.c"],
    includes = _LIB_INCLUDES,
    copts = _COMMON_COPTS,
    linkstatic = True,
    # Private: supplies compat objects and their include path to this library
    # without propagating the compat include directory to program compiles.
    implementation_deps = [":openssh_compat"],
    deps = [
        "@openssl//:openssl",
        "@zlib//:zlib",
    ],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "ssh",
    srcs = _SSH_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "scp",
    srcs = _SCP_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "sftp",
    srcs = _SFTP_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "ssh-add",
    srcs = _SSH_ADD_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "ssh-agent",
    srcs = _SSH_AGENT_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "ssh-keygen",
    srcs = _SSH_KEYGEN_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)

cc_binary(
    name = "ssh-keyscan",
    srcs = _SSH_KEYSCAN_SRCS,
    includes = _PROGRAM_INCLUDES,
    copts = _COMMON_COPTS,
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":openssh_lib"],
    target_compatible_with = _SUPPORTED,
)
"""

def _openssh_client_archive_impl(ctx):
    pin = _parse_pin(ctx)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )

    # Install each committed configure-generated file at its overlay/-relative
    # path. This restores config.h and the openbsd-compat/include shims without
    # running configure at build time.
    overlay_root = ctx.path(ctx.attr.overlay)
    if not overlay_root.is_dir:
        fail("third_party/openssh-client: overlay must resolve to a directory")
    for relative in _OVERLAY_FILES:
        ctx.file(relative, ctx.read(_child_path(overlay_root, relative)))

    ctx.file("BUILD.bazel", _render_build_file())

_openssh_client_archive = repository_rule(
    implementation = _openssh_client_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "overlay": attr.label(
            default = Label("//third_party/openssh-client:overlay"),
            allow_files = True,
        ),
    },
    doc = "Fetches the OpenSSH source archive pinned in pin.json, installs the committed configure outputs, and generates BUILD.bazel.",
)

def _openssh_client_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _openssh_client_archive(
                name = tag.name,
                pin = tag.pin,
            )

openssh_client = module_extension(
    implementation = _openssh_client_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
            },
        ),
    },
)
