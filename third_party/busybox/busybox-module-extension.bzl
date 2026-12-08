"""Module extension for the pinned BusyBox source archive.

pin.json is the single source of truth for the archive's name, version, URL,
sha256, asset, source_only, and strip_prefix. The extension downloads the
pinned BusyBox source tarball from busybox.net, strips its top-level directory,
installs the committed configure/make outputs under //third_party/busybox:overlay
at their upstream relative paths, and generates the external repo's
BUILD.bazel from code.

The generated BUILD builds a real static BusyBox executable named `busybox`
from the pinned C translation units plus the committed generated headers. No
configure, make, or Kconfig runs at build time: the configuration (autoconf.h
and its dependent generated headers, applet tables, and compressed usage data)
is committed under overlay/ and installed by this repository rule.

The overlay pins the upstream defconfig with these changes:

  * CONFIG_ASH, CONFIG_HUSH, CONFIG_SH_IS_ASH, CONFIG_SH_IS_HUSH off and
    CONFIG_SH_IS_NONE=y, so the image must supply /bin/sh from bash.
  * CONFIG_STATIC=y for a static link.
  * CONFIG_TC off because 1.38.0's tc applet uses CBQ uapi removed from
    modern kernel headers.

Consumers wire this into MODULE.bazel:

       busybox = use_extension(
           "//third_party/busybox:busybox-module-extension.bzl",
           "busybox",
       )
       busybox.archive(name = "busybox")
       use_repo(busybox, "busybox")

Consumers then depend on //third_party/busybox:busybox; @busybox//:busybox is
the generated static executable.
"""

load(
    ":applets.bzl",
    "APPLETS",
    "features_from_autoconf",
    "render_applet_tables_h",
    "render_applets_h",
    "render_num_applets_h",
)

_PIN = Label("//third_party/busybox:pin.json")
_OVERLAY = Label("//third_party/busybox:overlay")
_HEX_DIGITS = "0123456789abcdef"

def _require(pin, field):
    value = pin.get(field)
    if value == None or value == "":
        fail("third_party/busybox/pin.json: missing required field %r" % field)
    if type(value) != "string":
        fail("third_party/busybox/pin.json: field %r must be a string" % field)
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
        fail("third_party/busybox/pin.json: source_only must be a boolean")
    if source_only and "binary" in pin:
        fail("third_party/busybox/pin.json: source_only pins must not set 'binary'")

    if not pin["upstream"].startswith("https://"):
        fail("third_party/busybox/pin.json: upstream %r is not https" % pin["upstream"])

    sha256 = pin["sha256"]
    if len(sha256) != 64:
        fail("third_party/busybox/pin.json: sha256 %r is not 64 hex digits" % sha256)
    if not _is_lower_hex(sha256):
        fail("third_party/busybox/pin.json: sha256 %r is not lowercase hex" % sha256)

    if not source_only:
        _require(pin, "binary_sha256")
        binary_sha256 = pin["binary_sha256"]
        if len(binary_sha256) != 64:
            fail("third_party/busybox/pin.json: binary_sha256 %r is not 64 hex digits" % binary_sha256)
        if not _is_lower_hex(binary_sha256):
            fail("third_party/busybox/pin.json: binary_sha256 %r is not lowercase hex" % binary_sha256)

    upstream_basename = pin["upstream"].split("#")[0].split("?")[0].split("/")[-1]
    if pin["asset"] != upstream_basename:
        fail("third_party/busybox/pin.json: asset %r does not match upstream basename %r" % (pin["asset"], upstream_basename))

    if "strip_prefix" not in pin:
        fail("third_party/busybox/pin.json: missing required field 'strip_prefix'")
    strip_prefix = pin["strip_prefix"]
    if type(strip_prefix) != "string" or strip_prefix == "":
        fail("third_party/busybox/pin.json: strip_prefix must be a non-empty string")
    if strip_prefix.startswith("/") or "\\" in strip_prefix:
        fail("third_party/busybox/pin.json: strip_prefix %r must be a relative POSIX path" % strip_prefix)
    for part in strip_prefix.split("/"):
        if part == "..":
            fail("third_party/busybox/pin.json: strip_prefix %r must not contain '..'" % strip_prefix)

    return pin

def _render_build_file():
    # srcs is the exact set of translation units the upstream defconfig's
    # `make V=1` compiles into BusyBox; the committed overlay supplies every
    # generated header those units include. hdrs globs the pinned include/ and
    # libbb/ headers plus the installed overlay headers.
    return '''load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")

package(default_visibility = ["//visibility:public"])

exports_files([
    "include/applets.h",
    "include/applet_tables.h",
    "include/NUM_APPLETS.h",
])

# Statically linked BusyBox built from the pinned source with the `sh` applet
# removed. See the package README for the exclusion rationale and the exact
# configure recipe whose outputs are committed under overlay/.
# All pinned and overlay headers are inputs to every translation unit: the
# pinned include/ and libbb/ trees plus the committed generated headers the
# extension installed at the repo root.
cc_library(
    name = "busybox_headers",
    hdrs = glob(["**/*.h"]),
    # These .c files are #included by a compiled translation unit rather than
    # compiled on their own (the upstream build links them via the same
    # #include), so they must be declared as textual headers to be staged.
    textual_hdrs = [
        "archival/libarchive/bz/blocksort.c",
        "archival/libarchive/bz/bzlib.c",
        "archival/libarchive/bz/compress.c",
        "archival/libarchive/bz/huffman.c",
        "archival/libarchive/lzo1x_c.c",
        "archival/libarchive/unxz/xz_dec_bcj.c",
        "archival/libarchive/unxz/xz_dec_lzma2.c",
        "archival/libarchive/unxz/xz_dec_stream.c",
        "coreutils/od_bloaty.c",
        "miscutils/dc.c",
        "libbb/pw_ascii64.c",
        "libbb/pw_encrypt_des.c",
        "libbb/pw_encrypt_md5.c",
        "libbb/pw_encrypt_sha.c",
        "libbb/pw_encrypt_yes.c",
        "libbb/xatonum_template.c",
        "libbb/yescrypt/alg-sha256.c",
        "libbb/yescrypt/alg-yescrypt-common.c",
        "libbb/yescrypt/alg-yescrypt-kdf.c",
        "networking/nc_bloaty.c",
        "sysklogd/logger.c",
        "sysklogd/syslogd.c",
        "util-linux/fdisk_aix.c",
        "util-linux/fdisk_gpt.c",
        "util-linux/fdisk_osf.c",
        "util-linux/fdisk_sgi.c",
        "util-linux/fdisk_sun.c",
    ],
    includes = [
        ".",
        "include",
        "libbb",
    ],
)

cc_binary(
    name = "busybox",
    srcs = [
        "applets/applets.c",
        "archival/bbunzip.c",
        "archival/bzip2.c",
        "archival/chksum_and_xwrite_tar_header.c",
        "archival/cpio.c",
        "archival/dpkg.c",
        "archival/dpkg_deb.c",
        "archival/gzip.c",
        "archival/libarchive/common.c",
        "archival/libarchive/data_align.c",
        "archival/libarchive/data_extract_all.c",
        "archival/libarchive/data_extract_to_command.c",
        "archival/libarchive/data_extract_to_stdout.c",
        "archival/libarchive/data_skip.c",
        "archival/libarchive/decompress_bunzip2.c",
        "archival/libarchive/decompress_gunzip.c",
        "archival/libarchive/decompress_unlzma.c",
        "archival/libarchive/decompress_unxz.c",
        "archival/libarchive/filter_accept_all.c",
        "archival/libarchive/filter_accept_list.c",
        "archival/libarchive/filter_accept_list_reassign.c",
        "archival/libarchive/filter_accept_reject_list.c",
        "archival/libarchive/find_list_entry.c",
        "archival/libarchive/get_header_ar.c",
        "archival/libarchive/get_header_cpio.c",
        "archival/libarchive/get_header_tar_bz2.c",
        "archival/libarchive/get_header_tar.c",
        "archival/libarchive/get_header_tar_gz.c",
        "archival/libarchive/get_header_tar_lzma.c",
        "archival/libarchive/get_header_tar_xz.c",
        "archival/libarchive/header_list.c",
        "archival/libarchive/header_skip.c",
        "archival/libarchive/header_verbose_list.c",
        "archival/libarchive/init_handle.c",
        "archival/libarchive/lzo1x_1.c",
        "archival/libarchive/lzo1x_1o.c",
        "archival/libarchive/lzo1x_d.c",
        "archival/libarchive/open_transformer.c",
        "archival/libarchive/seek_by_jump.c",
        "archival/libarchive/seek_by_read.c",
        "archival/libarchive/unpack_ar_archive.c",
        "archival/libarchive/unsafe_prefix.c",
        "archival/libarchive/unsafe_symlink_target.c",
        "archival/lzop.c",
        "archival/rpm.c",
        "archival/tar.c",
        "archival/unzip.c",
        "console-tools/chvt.c",
        "console-tools/clear.c",
        "console-tools/deallocvt.c",
        "console-tools/dumpkmap.c",
        "console-tools/fgconsole.c",
        "console-tools/kbd_mode.c",
        "console-tools/loadfont.c",
        "console-tools/loadkmap.c",
        "console-tools/openvt.c",
        "console-tools/reset.c",
        "console-tools/resize.c",
        "console-tools/setconsole.c",
        "console-tools/setkeycodes.c",
        "console-tools/setlogcons.c",
        "console-tools/showkey.c",
        "coreutils/basename.c",
        "coreutils/cat.c",
        "coreutils/chgrp.c",
        "coreutils/chmod.c",
        "coreutils/chown.c",
        "coreutils/chroot.c",
        "coreutils/cksum.c",
        "coreutils/comm.c",
        "coreutils/cp.c",
        "coreutils/cut.c",
        "coreutils/date.c",
        "coreutils/dd.c",
        "coreutils/df.c",
        "coreutils/dirname.c",
        "coreutils/dos2unix.c",
        "coreutils/du.c",
        "coreutils/echo.c",
        "coreutils/env.c",
        "coreutils/expand.c",
        "coreutils/expr.c",
        "coreutils/factor.c",
        "coreutils/false.c",
        "coreutils/fold.c",
        "coreutils/head.c",
        "coreutils/hostid.c",
        "coreutils/id.c",
        "coreutils/install.c",
        "coreutils/libcoreutils/cp_mv_stat.c",
        "coreutils/libcoreutils/getopt_mk_fifo_nod.c",
        "coreutils/link.c",
        "coreutils/ln.c",
        "coreutils/logname.c",
        "coreutils/ls.c",
        "coreutils/md5_sha1_sum.c",
        "coreutils/mkdir.c",
        "coreutils/mkfifo.c",
        "coreutils/mknod.c",
        "coreutils/mktemp.c",
        "coreutils/mv.c",
        "coreutils/nice.c",
        "coreutils/nl.c",
        "coreutils/nohup.c",
        "coreutils/nproc.c",
        "coreutils/od.c",
        "coreutils/paste.c",
        "coreutils/printenv.c",
        "coreutils/printf.c",
        "coreutils/pwd.c",
        "coreutils/readlink.c",
        "coreutils/realpath.c",
        "coreutils/rm.c",
        "coreutils/rmdir.c",
        "coreutils/seq.c",
        "coreutils/shred.c",
        "coreutils/shuf.c",
        "coreutils/sleep.c",
        "coreutils/sort.c",
        "coreutils/split.c",
        "coreutils/stat.c",
        "coreutils/stty.c",
        "coreutils/sum.c",
        "coreutils/sync.c",
        "coreutils/tac.c",
        "coreutils/tail.c",
        "coreutils/tee.c",
        "coreutils/test.c",
        "coreutils/test_ptr_hack.c",
        "coreutils/timeout.c",
        "coreutils/touch.c",
        "coreutils/tr.c",
        "coreutils/true.c",
        "coreutils/truncate.c",
        "coreutils/tsort.c",
        "coreutils/tty.c",
        "coreutils/uname.c",
        "coreutils/uniq.c",
        "coreutils/unlink.c",
        "coreutils/usleep.c",
        "coreutils/uudecode.c",
        "coreutils/uuencode.c",
        "coreutils/wc.c",
        "coreutils/whoami.c",
        "coreutils/who.c",
        "coreutils/yes.c",
        "debianutils/pipe_progress.c",
        "debianutils/run_parts.c",
        "debianutils/start_stop_daemon.c",
        "debianutils/which.c",
        "e2fsprogs/chattr.c",
        "e2fsprogs/e2fs_lib.c",
        "e2fsprogs/fsck.c",
        "e2fsprogs/lsattr.c",
        "editors/awk.c",
        "editors/cmp.c",
        "editors/diff.c",
        "editors/ed.c",
        "editors/patch.c",
        "editors/sed.c",
        "editors/vi.c",
        "findutils/find.c",
        "findutils/grep.c",
        "findutils/xargs.c",
        "init/bootchartd.c",
        "init/halt.c",
        "init/init.c",
        "klibc-utils/resume.c",
        "libbb/alloc_affinity.c",
        "libbb/appletlib.c",
        "libbb/ask_confirmation.c",
        "libbb/auto_string.c",
        "libbb/bb_askpass.c",
        "libbb/bb_bswap_64.c",
        "libbb/bb_cat.c",
        "libbb/bb_do_delay.c",
        "libbb/bb_getgroups.c",
        "libbb/bb_get_servname_by_port.c",
        "libbb/bb_get_servport_by_name.c",
        "libbb/bb_getsockname.c",
        "libbb/bb_pwd.c",
        "libbb/bb_qsort.c",
        "libbb/bb_strtonum.c",
        "libbb/bitops.c",
        "libbb/capability.c",
        "libbb/c_escape.c",
        "libbb/change_identity.c",
        "libbb/chomp.c",
        "libbb/common_bufsiz.c",
        "libbb/compare_string_array.c",
        "libbb/concat_path_file.c",
        "libbb/concat_subpath_file.c",
        "libbb/const_hack.c",
        "libbb/copyfd.c",
        "libbb/copy_file.c",
        "libbb/correct_password.c",
        "libbb/crc32.c",
        "libbb/default_error_retval.c",
        "libbb/device_open.c",
        "libbb/dump.c",
        "libbb/duration.c",
        "libbb/endofname.c",
        "libbb/executable.c",
        "libbb/fclose_nonstdin.c",
        "libbb/fflush_stdout_and_exit.c",
        "libbb/fgets_str.c",
        "libbb/find_mount_point.c",
        "libbb/find_pid_by_name.c",
        "libbb/find_root_device.c",
        "libbb/full_write.c",
        "libbb/get_console.c",
        "libbb/get_cpu_count.c",
        "libbb/get_last_path_component.c",
        "libbb/get_line_from_file.c",
        "libbb/getopt32.c",
        "libbb/getopt_allopts.c",
        "libbb/getpty.c",
        "libbb/get_shell_name.c",
        "libbb/get_volsize.c",
        "libbb/hash_hmac.c",
        "libbb/hash_md5_sha.c",
        "libbb/hash_sha256_block.c",
        "libbb/herror_msg.c",
        "libbb/human_readable.c",
        "libbb/inet_cksum.c",
        "libbb/inet_common.c",
        "libbb/in_ether.c",
        "libbb/inode_hash.c",
        "libbb/ioloop.c",
        "libbb/isdirectory.c",
        "libbb/isqrt.c",
        "libbb/iterate_on_dir.c",
        "libbb/kernel_version.c",
        "libbb/last_char_is.c",
        "libbb/lineedit.c",
        "libbb/lineedit_ptr_hack.c",
        "libbb/llist.c",
        "libbb/logenv.c",
        "libbb/login.c",
        "libbb/loop.c",
        "libbb/makedev.c",
        "libbb/make_directory.c",
        "libbb/match_fstype.c",
        "libbb/messages.c",
        "libbb/missing_syscalls.c",
        "libbb/mode_string.c",
        "libbb/nuke_str.c",
        "libbb/obscure.c",
        "libbb/parse_config.c",
        "libbb/parse_mode.c",
        "libbb/percent_decode.c",
        "libbb/perror_msg.c",
        "libbb/perror_nomsg_and_die.c",
        "libbb/perror_nomsg.c",
        "libbb/pidfile.c",
        "libbb/platform.c",
        "libbb/poll_with_signals.c",
        "libbb/popcnt.c",
        "libbb/printable.c",
        "libbb/printable_string.c",
        "libbb/print_flags.c",
        "libbb/print_numbered_lines.c",
        "libbb/process_escape_sequence.c",
        "libbb/procps.c",
        "libbb/progress.c",
        "libbb/ptr_to_globals.c",
        "libbb/pw_encrypt.c",
        "libbb/read.c",
        "libbb/read_key.c",
        "libbb/read_printf.c",
        "libbb/recursive_action.c",
        "libbb/remove_file.c",
        "libbb/replace.c",
        "libbb/rtc.c",
        "libbb/run_shell.c",
        "libbb/safe_gethostname.c",
        "libbb/safe_poll.c",
        "libbb/safe_strncpy.c",
        "libbb/safe_write.c",
        "libbb/securetty.c",
        "libbb/setup_environment.c",
        "libbb/signals.c",
        "libbb/simplify_path.c",
        "libbb/single_argv.c",
        "libbb/skip_whitespace.c",
        "libbb/speed_table.c",
        "libbb/strrstr.c",
        "libbb/str_tolower.c",
        "libbb/sysconf.c",
        "libbb/time.c",
        "libbb/trim.c",
        "libbb/ubi.c",
        "libbb/udp_io.c",
        "libbb/unicode.c",
        "libbb/update_passwd.c",
        "libbb/u_signal_names.c",
        "libbb/utmp.c",
        "libbb/uuencode.c",
        "libbb/verror_msg.c",
        "libbb/vfork_daemon_rexec.c",
        "libbb/warn_ignoring_args.c",
        "libbb/wfopen.c",
        "libbb/wfopen_input.c",
        "libbb/write.c",
        "libbb/xatonum.c",
        "libbb/xconnect.c",
        "libbb/xfunc_die.c",
        "libbb/xfuncs.c",
        "libbb/xfuncs_printf.c",
        "libbb/xgetcwd.c",
        "libbb/xgethostbyname.c",
        "libbb/xreadlink.c",
        "libbb/xrealloc_vector.c",
        "libbb/xregcomp.c",
        "libbb/yescrypt/y.c",
        "libpwdgrp/pwd_grp.c",
        "libpwdgrp/uidgid_get.c",
        "loginutils/addgroup.c",
        "loginutils/add-remove-shell.c",
        "loginutils/adduser.c",
        "loginutils/chpasswd.c",
        "loginutils/cryptpw.c",
        "loginutils/deluser.c",
        "loginutils/getty.c",
        "loginutils/login.c",
        "loginutils/passwd.c",
        "loginutils/su.c",
        "loginutils/sulogin.c",
        "loginutils/vlock.c",
        "mailutils/mail.c",
        "mailutils/makemime.c",
        "mailutils/popmaildir.c",
        "mailutils/reformime.c",
        "mailutils/sendmail.c",
        "miscutils/adjtimex.c",
        "miscutils/ascii.c",
        "miscutils/bc.c",
        "miscutils/beep.c",
        "miscutils/chat.c",
        "miscutils/conspy.c",
        "miscutils/crond.c",
        "miscutils/crontab.c",
        "miscutils/devmem.c",
        "miscutils/fbsplash.c",
        "miscutils/getfattr.c",
        "miscutils/hdparm.c",
        "miscutils/hexedit.c",
        "miscutils/i2c_tools.c",
        "miscutils/less.c",
        "miscutils/lsscsi.c",
        "miscutils/makedevs.c",
        "miscutils/man.c",
        "miscutils/microcom.c",
        "miscutils/mt.c",
        "miscutils/nandwrite.c",
        "miscutils/partprobe.c",
        "miscutils/raidautorun.c",
        "miscutils/readahead.c",
        "miscutils/runlevel.c",
        "miscutils/rx.c",
        "miscutils/seedrng.c",
        "miscutils/setfattr.c",
        "miscutils/setserial.c",
        "miscutils/strings.c",
        "miscutils/time.c",
        "miscutils/tree.c",
        "miscutils/ts.c",
        "miscutils/ttysize.c",
        "miscutils/ubirename.c",
        "miscutils/ubi_tools.c",
        "miscutils/volname.c",
        "miscutils/watchdog.c",
        "modutils/modinfo.c",
        "modutils/modprobe-small.c",
        "modutils/modutils.c",
        "networking/arp.c",
        "networking/arping.c",
        "networking/brctl.c",
        "networking/dnsd.c",
        "networking/ether-wake.c",
        "networking/ftpd.c",
        "networking/ftpgetput.c",
        "networking/hostname.c",
        "networking/httpd.c",
        "networking/ifconfig.c",
        "networking/ifenslave.c",
        "networking/ifplugd.c",
        "networking/ifupdown.c",
        "networking/inetd.c",
        "networking/interface.c",
        "networking/ip.c",
        "networking/ipcalc.c",
        "networking/isrv.c",
        "networking/isrv_identd.c",
        "networking/libiproute/ipaddress.c",
        "networking/libiproute/iplink.c",
        "networking/libiproute/ipneigh.c",
        "networking/libiproute/ip_parse_common_args.c",
        "networking/libiproute/iproute.c",
        "networking/libiproute/iprule.c",
        "networking/libiproute/iptunnel.c",
        "networking/libiproute/libnetlink.c",
        "networking/libiproute/ll_addr.c",
        "networking/libiproute/ll_map.c",
        "networking/libiproute/ll_proto.c",
        "networking/libiproute/ll_types.c",
        "networking/libiproute/rtm_map.c",
        "networking/libiproute/rt_names.c",
        "networking/libiproute/utils.c",
        "networking/nameif.c",
        "networking/nbd-client.c",
        "networking/nc.c",
        "networking/netstat.c",
        "networking/nslookup.c",
        "networking/ntpd.c",
        "networking/parse_pasv_epsv.c",
        "networking/ping.c",
        "networking/pscan.c",
        "networking/route.c",
        "networking/slattach.c",
        "networking/ssl_client.c",
        "networking/ssl_server.c",
        "networking/tcpudp.c",
        "networking/tcpudp_perhost.c",
        "networking/telnet.c",
        "networking/telnetd.c",
        "networking/tftp.c",
        "networking/tls_aes.c",
        "networking/tls_aesgcm.c",
        "networking/tls.c",
        "networking/tls_fe.c",
        "networking/tls_pstm.c",
        "networking/tls_pstm_montgomery_reduce.c",
        "networking/tls_pstm_mul_comba.c",
        "networking/tls_pstm_sqr_comba.c",
        "networking/tls_rsa.c",
        "networking/tls_sp_c32.c",
        "networking/traceroute.c",
        "networking/tunctl.c",
        "networking/udhcp/arpping.c",
        "networking/udhcp/common.c",
        "networking/udhcp/d6_dhcpc.c",
        "networking/udhcp/d6_packet.c",
        "networking/udhcp/d6_socket.c",
        "networking/udhcp/dhcpc.c",
        "networking/udhcp/dhcpd.c",
        "networking/udhcp/dhcprelay.c",
        "networking/udhcp/domain_codec.c",
        "networking/udhcp/dumpleases.c",
        "networking/udhcp/packet.c",
        "networking/udhcp/signalpipe.c",
        "networking/udhcp/socket.c",
        "networking/vconfig.c",
        "networking/wget.c",
        "networking/whois.c",
        "networking/zcip.c",
        "printutils/lpd.c",
        "printutils/lpr.c",
        "procps/free.c",
        "procps/fuser.c",
        "procps/iostat.c",
        "procps/kill.c",
        "procps/lsof.c",
        "procps/mpstat.c",
        "procps/nmeter.c",
        "procps/pgrep.c",
        "procps/pidof.c",
        "procps/pmap.c",
        "procps/powertop.c",
        "procps/ps.c",
        "procps/pstree.c",
        "procps/pwdx.c",
        "procps/smemcap.c",
        "procps/sysctl.c",
        "procps/top.c",
        "procps/uptime.c",
        "procps/vmstat.c",
        "procps/watch.c",
        "runit/chpst.c",
        "runit/runsv.c",
        "runit/runsvdir.c",
        "runit/sv.c",
        "runit/svlogd.c",
        "shell/cttyhack.c",
        "shell/hush.c",
        "shell/match.c",
        "shell/math.c",
        "shell/random.c",
        "shell/shell_common.c",
        "sysklogd/klogd.c",
        "sysklogd/logread.c",
        "sysklogd/syslogd_and_logger.c",
        "util-linux/acpid.c",
        "util-linux/blkdiscard.c",
        "util-linux/blkid.c",
        "util-linux/blockdev.c",
        "util-linux/cal.c",
        "util-linux/chrt.c",
        "util-linux/dmesg.c",
        "util-linux/eject.c",
        "util-linux/fallocate.c",
        "util-linux/fatattr.c",
        "util-linux/fbset.c",
        "util-linux/fdformat.c",
        "util-linux/fdisk.c",
        "util-linux/findfs.c",
        "util-linux/flock.c",
        "util-linux/freeramdisk.c",
        "util-linux/fsck_minix.c",
        "util-linux/fsfreeze.c",
        "util-linux/fstrim.c",
        "util-linux/getopt.c",
        "util-linux/hexdump.c",
        "util-linux/hexdump_xxd.c",
        "util-linux/hwclock.c",
        "util-linux/ionice.c",
        "util-linux/ipcrm.c",
        "util-linux/ipcs.c",
        "util-linux/last_fancy.c",
        "util-linux/losetup.c",
        "util-linux/lsblk.c",
        "util-linux/lspci.c",
        "util-linux/lsusb.c",
        "util-linux/mdev.c",
        "util-linux/mesg.c",
        "util-linux/mkfs_ext2.c",
        "util-linux/mkfs_minix.c",
        "util-linux/mkfs_vfat.c",
        "util-linux/mkswap.c",
        "util-linux/more.c",
        "util-linux/mount.c",
        "util-linux/mountpoint.c",
        "util-linux/nsenter.c",
        "util-linux/pivot_root.c",
        "util-linux/rdate.c",
        "util-linux/rdev.c",
        "util-linux/readprofile.c",
        "util-linux/renice.c",
        "util-linux/rev.c",
        "util-linux/rtcwake.c",
        "util-linux/script.c",
        "util-linux/scriptreplay.c",
        "util-linux/setarch.c",
        "util-linux/setpriv.c",
        "util-linux/setsid.c",
        "util-linux/swaponoff.c",
        "util-linux/switch_root.c",
        "util-linux/taskset.c",
        "util-linux/uevent.c",
        "util-linux/umount.c",
        "util-linux/unshare.c",
        "util-linux/uuidgen.c",
        "util-linux/volume_id/bcache.c",
        "util-linux/volume_id/btrfs.c",
        "util-linux/volume_id/cramfs.c",
        "util-linux/volume_id/erofs.c",
        "util-linux/volume_id/exfat.c",
        "util-linux/volume_id/ext.c",
        "util-linux/volume_id/f2fs.c",
        "util-linux/volume_id/fat.c",
        "util-linux/volume_id/get_devname.c",
        "util-linux/volume_id/hfs.c",
        "util-linux/volume_id/iso9660.c",
        "util-linux/volume_id/jfs.c",
        "util-linux/volume_id/lfs.c",
        "util-linux/volume_id/linux_raid.c",
        "util-linux/volume_id/linux_swap.c",
        "util-linux/volume_id/luks.c",
        "util-linux/volume_id/minix.c",
        "util-linux/volume_id/nilfs.c",
        "util-linux/volume_id/ntfs.c",
        "util-linux/volume_id/ocfs2.c",
        "util-linux/volume_id/reiserfs.c",
        "util-linux/volume_id/romfs.c",
        "util-linux/volume_id/squashfs.c",
        "util-linux/volume_id/sysv.c",
        "util-linux/volume_id/ubifs.c",
        "util-linux/volume_id/udf.c",
        "util-linux/volume_id/util.c",
        "util-linux/volume_id/volume_id.c",
        "util-linux/volume_id/xfs.c",
        "util-linux/wall.c",
    ],
    includes = [
        ".",
        "include",
        "libbb",
    ],
    copts = [
        "-D_GNU_SOURCE",
        "-DHAVE_CONFIG_H",
        "-DNDEBUG",
        "-D_LARGEFILE_SOURCE",
        "-D_LARGEFILE64_SOURCE",
        "-D_FILE_OFFSET_BITS=64",
        "-D_TIME_BITS=64",
        '-DBB_VER=\\\\\\"1.38.0\\\\\\"',
        "-include",
        "include/autoconf.h",
        "-std=gnu99",
        "-funsigned-char",
    ],
    linkopts = ["-static"],
    linkstatic = True,
    deps = [":busybox_headers"],
)

# Shipped _defconfig examples under configs/ (e.g. android_defconfig).
filegroup(
    name = "configs",
    srcs = glob(["configs/**"]),
    visibility = ["//visibility:public"],
)
'''

def _overlay_files(root):
    files = []
    pending = [("", root)]
    for _ in range(32):
        if not pending:
            break
        next_pending = []
        for prefix, directory in pending:
            for child in directory.readdir():
                name = child.basename
                relative = name if prefix == "" else prefix + "/" + name
                if child.is_dir:
                    next_pending.append((relative, child))
                else:
                    files.append((child, relative))
        pending = next_pending
    if pending:
        fail("third_party/busybox overlay: directory nesting exceeds 32 levels")
    return files

# These three headers are rendered from APPLETS. They are not installed from
# the committed overlay even if an old copy is present, so generated output
# always wins (the repository rule writes them again after the overlay).
_GENERATED_HEADERS = [
    "include/applets.h",
    "include/applet_tables.h",
    "include/NUM_APPLETS.h",
]

def _install_overlay(ctx):
    # The overlay target is a filegroup whose directory mirrors the source
    # tree. Walk it so every committed file lands at its path relative to
    # overlay/ without hardcoding the file list. The walk also yields the
    # autoconf.h text used to derive applet-table feature flags.
    #
    # Residual risk: ctx.path(filegroup) returns a directory and the walk uses
    # readdir, which Bazel does not model as declared inputs. If the overlay is
    # replaced on disk without a watch-fs event, run
    # `bazel sync --only=busybox` to force a refetch. The applet data itself is
    # keyed by the applets_json attribute below and is not affected.
    root = ctx.path(ctx.attr.overlay)
    if not root.is_dir:
        fail("third_party/busybox overlay: %s is not a directory" % root)
    autoconf = None
    for file, relative in _overlay_files(root):
        if relative in _GENERATED_HEADERS:
            continue
        content = ctx.read(file)
        if relative == "include/autoconf.h":
            autoconf = content
        ctx.file(relative, content)
    if autoconf == None:
        fail("third_party/busybox overlay: missing include/autoconf.h")
    return autoconf

def _decode_applets(raw):
    applets = json.decode(raw)
    if type(applets) != "list":
        fail("third_party/busybox: applets_json must decode to a list")
    if len(applets) != 404:
        fail("third_party/busybox: applets_json must contain 404 applets, got %d" % len(applets))
    return applets

def _busybox_archive_impl(ctx):
    pin = _parse_pin(ctx)
    applets = _decode_applets(ctx.attr.applets_json)

    ctx.download_and_extract(
        url = pin["upstream"],
        sha256 = pin["sha256"],
        stripPrefix = pin["strip_prefix"],
    )
    autoconf = _install_overlay(ctx)
    features = features_from_autoconf(autoconf)
    ctx.file("include/applets.h", render_applets_h(applets))
    ctx.file("include/applet_tables.h", render_applet_tables_h(applets, features))
    ctx.file("include/NUM_APPLETS.h", render_num_applets_h(applets))
    ctx.file("BUILD.bazel", _render_build_file())

_busybox_archive = repository_rule(
    implementation = _busybox_archive_impl,
    attrs = {
        "pin": attr.label(
            default = _PIN,
            allow_single_file = True,
        ),
        "overlay": attr.label(
            default = _OVERLAY,
            allow_files = True,
        ),
        "applets_json": attr.string(
            mandatory = True,
            doc = "json.encode(APPLETS); an explicit key so applet changes refetch the repo.",
        ),
    },
    doc = "Fetches the source archive pinned in pin.json, installs the committed configure/make outputs, renders the applet headers from applets_json, and generates BUILD.bazel.",
)

def _busybox_impl(module_ctx):
    for mod in module_ctx.modules:
        for tag in mod.tags.archive:
            _busybox_archive(
                name = tag.name,
                pin = tag.pin,
                overlay = tag.overlay,
                applets_json = tag.applets_json,
            )

busybox = module_extension(
    implementation = _busybox_impl,
    tag_classes = {
        "archive": tag_class(
            attrs = {
                "name": attr.string(mandatory = True),
                "pin": attr.label(default = _PIN, allow_single_file = True),
                "overlay": attr.label(default = _OVERLAY, allow_files = True),
                "applets_json": attr.string(default = json.encode(APPLETS)),
            },
        ),
    },
)
