"""Canonical BusyBox applet table for the pinned 1.38.0 build.

This file is the single source of truth for the image's BusyBox applet set.
`APPLETS` is the enabled applet list (404 entries, sorted bytewise by name,
with `sh` deliberately excluded because the image supplies /bin/sh from bash).
The `overlay/include/applets.h`, `overlay/include/applet_tables.h`, and
`overlay/include/NUM_APPLETS.h` headers are not committed; they are generated
from this data by
`busybox-module-extension.bzl`; do not edit generated copies by hand.

The render functions below mirror BusyBox's own `applets/applet_tables.c`
output byte-for-byte for the pinned configuration. They validate the data at
the boundary (sorted, unique, no reserved or C-identifier violations) so a
malformed table fails loudly in the repository rule instead of producing a
subtly broken binary.
"""

APPLETS = [
    {"name": "[", "kind": "APPLET_NOFORK", "main": "test", "help": "test", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "[[", "kind": "APPLET_NOFORK", "main": "test", "help": "test", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "acpid", "kind": "APPLET", "main": "acpid", "help": "acpid", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "add-shell", "kind": "APPLET_NOEXEC", "main": "add_remove_shell", "help": "add_shell", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "addgroup", "kind": "APPLET_NOEXEC", "main": "addgroup", "help": "addgroup", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "adduser", "kind": "APPLET_NOEXEC", "main": "adduser", "help": "adduser", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "adjtimex", "kind": "APPLET_NOFORK", "main": "adjtimex", "help": "adjtimex", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "arch", "kind": "APPLET_NOFORK", "main": "uname", "help": "arch", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "arp", "kind": "APPLET", "main": "arp", "help": "arp", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "arping", "kind": "APPLET", "main": "arping", "help": "arping", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ascii", "kind": "APPLET", "main": "ascii", "help": "ascii", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "awk", "kind": "APPLET_NOEXEC", "main": "awk", "help": "awk", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "base32", "kind": "APPLET_ODDNAME", "main": "baseNUM", "help": "base32", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "base64", "kind": "APPLET_ODDNAME", "main": "baseNUM", "help": "base64", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "basename", "kind": "APPLET_NOFORK", "main": "basename", "help": "basename", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "bc", "kind": "APPLET", "main": "bc", "help": "bc", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "beep", "kind": "APPLET", "main": "beep", "help": "beep", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "blkdiscard", "kind": "APPLET_NOEXEC", "main": "blkdiscard", "help": "blkdiscard", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "blkid", "kind": "APPLET_NOEXEC", "main": "blkid", "help": "blkid", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "blockdev", "kind": "APPLET_NOEXEC", "main": "blockdev", "help": "blockdev", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "bootchartd", "kind": "APPLET", "main": "bootchartd", "help": "bootchartd", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "brctl", "kind": "APPLET_NOEXEC", "main": "brctl", "help": "brctl", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "bunzip2", "kind": "APPLET", "main": "bunzip2", "help": "bunzip2", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "bzcat", "kind": "APPLET_ODDNAME", "main": "bunzip2", "help": "bzcat", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "bzip2", "kind": "APPLET", "main": "bzip2", "help": "bzip2", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cal", "kind": "APPLET_NOEXEC", "main": "cal", "help": "cal", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cat", "kind": "APPLET", "main": "cat", "help": "cat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chat", "kind": "APPLET", "main": "chat", "help": "chat", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "chattr", "kind": "APPLET_NOEXEC", "main": "chattr", "help": "chattr", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chgrp", "kind": "APPLET_NOEXEC", "main": "chgrp", "help": "chgrp", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chmod", "kind": "APPLET_NOEXEC", "main": "chmod", "help": "chmod", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chown", "kind": "APPLET_NOEXEC", "main": "chown", "help": "chown", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chpasswd", "kind": "APPLET", "main": "chpasswd", "help": "chpasswd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "chpst", "kind": "APPLET_NOEXEC", "main": "chpst", "help": "chpst", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chroot", "kind": "APPLET_NOEXEC", "main": "chroot", "help": "chroot", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "chrt", "kind": "APPLET_NOEXEC", "main": "chrt", "help": "chrt", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "chvt", "kind": "APPLET_NOEXEC", "main": "chvt", "help": "chvt", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cksum", "kind": "APPLET_NOEXEC", "main": "cksum", "help": "cksum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "clear", "kind": "APPLET_NOFORK", "main": "clear", "help": "clear", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cmp", "kind": "APPLET", "main": "cmp", "help": "cmp", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "comm", "kind": "APPLET", "main": "comm", "help": "comm", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "conspy", "kind": "APPLET", "main": "conspy", "help": "conspy", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cp", "kind": "APPLET_NOEXEC", "main": "cp", "help": "cp", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cpio", "kind": "APPLET", "main": "cpio", "help": "cpio", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "crc32", "kind": "APPLET_NOEXEC", "main": "cksum", "help": "cksum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "crond", "kind": "APPLET", "main": "crond", "help": "crond", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "crontab", "kind": "APPLET", "main": "crontab", "help": "crontab", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_REQUIRE"},
    {"name": "cryptpw", "kind": "APPLET_NOEXEC", "main": "cryptpw", "help": "cryptpw", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cttyhack", "kind": "APPLET_NOEXEC", "main": "cttyhack", "help": "cttyhack", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "cut", "kind": "APPLET_NOEXEC", "main": "cut", "help": "cut", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "date", "kind": "APPLET_NOEXEC", "main": "date", "help": "date", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dc", "kind": "APPLET", "main": "dc", "help": "dc", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dd", "kind": "APPLET_NOEXEC", "main": "dd", "help": "dd", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "deallocvt", "kind": "APPLET_NOEXEC", "main": "deallocvt", "help": "deallocvt", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "delgroup", "kind": "APPLET_NOEXEC", "main": "deluser", "help": "delgroup", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "deluser", "kind": "APPLET_NOEXEC", "main": "deluser", "help": "deluser", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "depmod", "kind": "APPLET_ODDNAME", "main": "modprobe", "help": "depmod", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "devmem", "kind": "APPLET", "main": "devmem", "help": "devmem", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "df", "kind": "APPLET_NOEXEC", "main": "df", "help": "df", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dhcprelay", "kind": "APPLET", "main": "dhcprelay", "help": "dhcprelay", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "diff", "kind": "APPLET", "main": "diff", "help": "diff", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dirname", "kind": "APPLET_NOFORK", "main": "dirname", "help": "dirname", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dmesg", "kind": "APPLET", "main": "dmesg", "help": "dmesg", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dnsd", "kind": "APPLET", "main": "dnsd", "help": "dnsd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "dnsdomainname", "kind": "APPLET_NOEXEC", "main": "hostname", "help": "dnsdomainname", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dos2unix", "kind": "APPLET_NOEXEC", "main": "dos2unix", "help": "dos2unix", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dpkg", "kind": "APPLET", "main": "dpkg", "help": "dpkg", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dpkg-deb", "kind": "APPLET_ODDNAME", "main": "dpkg_deb", "help": "dpkg_deb", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "du", "kind": "APPLET", "main": "du", "help": "du", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dumpkmap", "kind": "APPLET_NOEXEC", "main": "dumpkmap", "help": "dumpkmap", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "dumpleases", "kind": "APPLET_NOEXEC", "main": "dumpleases", "help": "dumpleases", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "echo", "kind": "APPLET_NOFORK", "main": "echo", "help": "echo", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ed", "kind": "APPLET", "main": "ed", "help": "ed", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "egrep", "kind": "APPLET_ODDNAME", "main": "grep", "help": "egrep", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "eject", "kind": "APPLET", "main": "eject", "help": "eject", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "env", "kind": "APPLET_NOEXEC", "main": "env", "help": "env", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "envdir", "kind": "APPLET_NOEXEC", "main": "chpst", "help": "envdir", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "envuidgid", "kind": "APPLET_NOEXEC", "main": "chpst", "help": "envuidgid", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ether-wake", "kind": "APPLET_ODDNAME", "main": "ether_wake", "help": "ether_wake", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "expand", "kind": "APPLET", "main": "expand", "help": "expand", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "expr", "kind": "APPLET_NOEXEC", "main": "expr", "help": "expr", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "factor", "kind": "APPLET", "main": "factor", "help": "factor", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fakeidentd", "kind": "APPLET", "main": "fakeidentd", "help": "fakeidentd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fallocate", "kind": "APPLET", "main": "fallocate", "help": "fallocate", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "false", "kind": "APPLET_NOFORK", "main": "false", "help": "false", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fatattr", "kind": "APPLET_NOEXEC", "main": "fatattr", "help": "fatattr", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fbset", "kind": "APPLET", "main": "fbset", "help": "fbset", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fbsplash", "kind": "APPLET", "main": "fbsplash", "help": "fbsplash", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fdflush", "kind": "APPLET_ODDNAME", "main": "freeramdisk", "help": "fdflush", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fdformat", "kind": "APPLET", "main": "fdformat", "help": "fdformat", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fdisk", "kind": "APPLET", "main": "fdisk", "help": "fdisk", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fgconsole", "kind": "APPLET_NOEXEC", "main": "fgconsole", "help": "fgconsole", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fgrep", "kind": "APPLET_ODDNAME", "main": "grep", "help": "fgrep", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "find", "kind": "APPLET_NOEXEC", "main": "find", "help": "find", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "findfs", "kind": "APPLET", "main": "findfs", "help": "findfs", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_MAYBE"},
    {"name": "flock", "kind": "APPLET", "main": "flock", "help": "flock", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fold", "kind": "APPLET_NOEXEC", "main": "fold", "help": "fold", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "free", "kind": "APPLET_NOFORK", "main": "free", "help": "free", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "freeramdisk", "kind": "APPLET_NOEXEC", "main": "freeramdisk", "help": "freeramdisk", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fsck", "kind": "APPLET", "main": "fsck", "help": "fsck", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fsck.minix", "kind": "APPLET_ODDNAME", "main": "fsck_minix", "help": "fsck_minix", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fsfreeze", "kind": "APPLET_NOEXEC", "main": "fsfreeze", "help": "fsfreeze", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fstrim", "kind": "APPLET_NOEXEC", "main": "fstrim", "help": "fstrim", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "fsync", "kind": "APPLET_NOFORK", "main": "fsync", "help": "fsync", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ftpd", "kind": "APPLET", "main": "ftpd", "help": "ftpd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ftpget", "kind": "APPLET_ODDNAME", "main": "ftpgetput", "help": "ftpget", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ftpput", "kind": "APPLET_ODDNAME", "main": "ftpgetput", "help": "ftpput", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "fuser", "kind": "APPLET", "main": "fuser", "help": "fuser", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "getfattr", "kind": "APPLET_NOEXEC", "main": "getfattr", "help": "getfattr", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "getopt", "kind": "APPLET_NOEXEC", "main": "getopt", "help": "getopt", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "getty", "kind": "APPLET", "main": "getty", "help": "getty", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "grep", "kind": "APPLET", "main": "grep", "help": "grep", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "groups", "kind": "APPLET_NOEXEC", "main": "id", "help": "groups", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "gunzip", "kind": "APPLET", "main": "gunzip", "help": "gunzip", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "gzip", "kind": "APPLET", "main": "gzip", "help": "gzip", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "halt", "kind": "APPLET", "main": "halt", "help": "halt", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "hd", "kind": "APPLET_NOEXEC", "main": "hexdump", "help": "hd", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "hdparm", "kind": "APPLET", "main": "hdparm", "help": "hdparm", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "head", "kind": "APPLET_NOEXEC", "main": "head", "help": "head", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "hexdump", "kind": "APPLET_NOEXEC", "main": "hexdump", "help": "hexdump", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "hexedit", "kind": "APPLET", "main": "hexedit", "help": "hexedit", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "hostid", "kind": "APPLET_NOFORK", "main": "hostid", "help": "hostid", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "hostname", "kind": "APPLET_NOEXEC", "main": "hostname", "help": "hostname", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "httpd", "kind": "APPLET", "main": "httpd", "help": "httpd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "hwclock", "kind": "APPLET", "main": "hwclock", "help": "hwclock", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "i2cdetect", "kind": "APPLET", "main": "i2cdetect", "help": "i2cdetect", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "i2cdump", "kind": "APPLET", "main": "i2cdump", "help": "i2cdump", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "i2cget", "kind": "APPLET", "main": "i2cget", "help": "i2cget", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "i2cset", "kind": "APPLET", "main": "i2cset", "help": "i2cset", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "i2ctransfer", "kind": "APPLET", "main": "i2ctransfer", "help": "i2ctransfer", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "id", "kind": "APPLET_NOEXEC", "main": "id", "help": "id", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ifconfig", "kind": "APPLET", "main": "ifconfig", "help": "ifconfig", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ifdown", "kind": "APPLET_ODDNAME", "main": "ifupdown", "help": "ifdown", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ifenslave", "kind": "APPLET_NOEXEC", "main": "ifenslave", "help": "ifenslave", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ifplugd", "kind": "APPLET", "main": "ifplugd", "help": "ifplugd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ifup", "kind": "APPLET_ODDNAME", "main": "ifupdown", "help": "ifup", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "inetd", "kind": "APPLET", "main": "inetd", "help": "inetd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "init", "kind": "APPLET", "main": "init", "help": "init", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "insmod", "kind": "APPLET_NOEXEC", "main": "modprobe", "help": "insmod", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "install", "kind": "APPLET", "main": "install", "help": "install", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ionice", "kind": "APPLET_NOEXEC", "main": "ionice", "help": "ionice", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "iostat", "kind": "APPLET", "main": "iostat", "help": "iostat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ip", "kind": "APPLET_NOEXEC", "main": "ip", "help": "ip", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ipaddr", "kind": "APPLET_NOEXEC", "main": "ipaddr", "help": "ipaddr", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ipcalc", "kind": "APPLET_NOEXEC", "main": "ipcalc", "help": "ipcalc", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ipcrm", "kind": "APPLET_NOEXEC", "main": "ipcrm", "help": "ipcrm", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ipcs", "kind": "APPLET_NOEXEC", "main": "ipcs", "help": "ipcs", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "iplink", "kind": "APPLET_NOEXEC", "main": "iplink", "help": "iplink", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ipneigh", "kind": "APPLET_NOEXEC", "main": "ipneigh", "help": "ipneigh", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "iproute", "kind": "APPLET_NOEXEC", "main": "iproute", "help": "iproute", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "iprule", "kind": "APPLET_NOEXEC", "main": "iprule", "help": "iprule", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "iptunnel", "kind": "APPLET_NOEXEC", "main": "iptunnel", "help": "iptunnel", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "kbd_mode", "kind": "APPLET_NOEXEC", "main": "kbd_mode", "help": "kbd_mode", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "kill", "kind": "APPLET_NOFORK", "main": "kill", "help": "kill", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "killall", "kind": "APPLET_NOFORK", "main": "kill", "help": "killall", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "killall5", "kind": "APPLET_NOFORK", "main": "kill", "help": "killall5", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "klogd", "kind": "APPLET", "main": "klogd", "help": "klogd", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "last", "kind": "APPLET", "main": "last", "help": "last", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "less", "kind": "APPLET", "main": "less", "help": "less", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "link", "kind": "APPLET_NOFORK", "main": "link", "help": "link", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "linux32", "kind": "APPLET_NOEXEC", "main": "setarch", "help": "linux32", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "linux64", "kind": "APPLET_NOEXEC", "main": "setarch", "help": "linux64", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "linuxrc", "kind": "APPLET_ODDNAME", "main": "init", "help": "linuxrc", "loc": "BB_DIR_ROOT", "suid": "BB_SUID_DROP"},
    {"name": "ln", "kind": "APPLET_NOEXEC", "main": "ln", "help": "ln", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "loadfont", "kind": "APPLET_NOEXEC", "main": "loadfont", "help": "loadfont", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "loadkmap", "kind": "APPLET_NOEXEC", "main": "loadkmap", "help": "loadkmap", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "logger", "kind": "APPLET", "main": "logger", "help": "logger", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "login", "kind": "APPLET", "main": "login", "help": "login", "loc": "BB_DIR_BIN", "suid": "BB_SUID_REQUIRE"},
    {"name": "logname", "kind": "APPLET_NOFORK", "main": "logname", "help": "logname", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "logread", "kind": "APPLET", "main": "logread", "help": "logread", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "losetup", "kind": "APPLET_NOEXEC", "main": "losetup", "help": "losetup", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "lpd", "kind": "APPLET", "main": "lpd", "help": "lpd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "lpq", "kind": "APPLET_ODDNAME", "main": "lpqr", "help": "lpq", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lpr", "kind": "APPLET_ODDNAME", "main": "lpqr", "help": "lpr", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ls", "kind": "APPLET_NOEXEC", "main": "ls", "help": "ls", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lsattr", "kind": "APPLET_NOEXEC", "main": "lsattr", "help": "lsattr", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lsblk", "kind": "APPLET", "main": "lsblk", "help": "lsblk", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lsmod", "kind": "APPLET_NOEXEC", "main": "lsmod", "help": "lsmod", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "lsof", "kind": "APPLET", "main": "lsof", "help": "lsof", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lspci", "kind": "APPLET_NOEXEC", "main": "lspci", "help": "lspci", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lsscsi", "kind": "APPLET_NOEXEC", "main": "lsscsi", "help": "lsscsi", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lsusb", "kind": "APPLET_NOEXEC", "main": "lsusb", "help": "lsusb", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lzcat", "kind": "APPLET_ODDNAME", "main": "unlzma", "help": "lzcat", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lzma", "kind": "APPLET_ODDNAME", "main": "unlzma", "help": "lzma", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "lzop", "kind": "APPLET", "main": "lzop", "help": "lzop", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "makedevs", "kind": "APPLET_NOEXEC", "main": "makedevs", "help": "makedevs", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "makemime", "kind": "APPLET", "main": "makemime", "help": "makemime", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "man", "kind": "APPLET", "main": "man", "help": "man", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "md5sum", "kind": "APPLET_NOEXEC", "main": "md5_sha1_sum", "help": "md5sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mdev", "kind": "APPLET", "main": "mdev", "help": "mdev", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mesg", "kind": "APPLET_NOFORK", "main": "mesg", "help": "mesg", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "microcom", "kind": "APPLET", "main": "microcom", "help": "microcom", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mim", "kind": "APPLET_SCRIPTED", "main": "scripted", "help": "mim", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mkdir", "kind": "APPLET_NOFORK", "main": "mkdir", "help": "mkdir", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mkdosfs", "kind": "APPLET_ODDNAME", "main": "mkfs_vfat", "help": "mkfs_vfat", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mke2fs", "kind": "APPLET_ODDNAME", "main": "mkfs_ext2", "help": "mkfs_ext2", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mkfifo", "kind": "APPLET_NOEXEC", "main": "mkfifo", "help": "mkfifo", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mkfs.ext2", "kind": "APPLET_ODDNAME", "main": "mkfs_ext2", "help": "mkfs_ext2", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mkfs.minix", "kind": "APPLET_ODDNAME", "main": "mkfs_minix", "help": "mkfs_minix", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mkfs.vfat", "kind": "APPLET_ODDNAME", "main": "mkfs_vfat", "help": "mkfs_vfat", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mknod", "kind": "APPLET_NOEXEC", "main": "mknod", "help": "mknod", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mkpasswd", "kind": "APPLET_NOEXEC", "main": "cryptpw", "help": "cryptpw", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mkswap", "kind": "APPLET", "main": "mkswap", "help": "mkswap", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "mktemp", "kind": "APPLET_NOEXEC", "main": "mktemp", "help": "mktemp", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "modinfo", "kind": "APPLET_NOEXEC", "main": "modinfo", "help": "modinfo", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "modprobe", "kind": "APPLET_NOEXEC", "main": "modprobe", "help": "modprobe", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "more", "kind": "APPLET", "main": "more", "help": "more", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mount", "kind": "APPLET", "main": "mount", "help": "mount", "loc": "BB_DIR_BIN", "suid": "BB_SUID_MAYBE"},
    {"name": "mountpoint", "kind": "APPLET_NOEXEC", "main": "mountpoint", "help": "mountpoint", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mpstat", "kind": "APPLET", "main": "mpstat", "help": "mpstat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mt", "kind": "APPLET", "main": "mt", "help": "mt", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "mv", "kind": "APPLET_NOEXEC", "main": "mv", "help": "mv", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nameif", "kind": "APPLET_NOEXEC", "main": "nameif", "help": "nameif", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "nanddump", "kind": "APPLET_ODDNAME", "main": "nandwrite", "help": "nanddump", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "nandwrite", "kind": "APPLET", "main": "nandwrite", "help": "nandwrite", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "nbd-client", "kind": "APPLET_NOEXEC", "main": "nbdclient", "help": "nbdclient", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "nc", "kind": "APPLET", "main": "nc", "help": "nc", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "netstat", "kind": "APPLET", "main": "netstat", "help": "netstat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nice", "kind": "APPLET_NOEXEC", "main": "nice", "help": "nice", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nl", "kind": "APPLET", "main": "nl", "help": "nl", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nmeter", "kind": "APPLET", "main": "nmeter", "help": "nmeter", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nohup", "kind": "APPLET_NOEXEC", "main": "nohup", "help": "nohup", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nologin", "kind": "APPLET_SCRIPTED", "main": "scripted", "help": "nologin", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "nproc", "kind": "APPLET_NOFORK", "main": "nproc", "help": "nproc", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nsenter", "kind": "APPLET", "main": "nsenter", "help": "nsenter", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "nslookup", "kind": "APPLET", "main": "nslookup", "help": "nslookup", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ntpd", "kind": "APPLET", "main": "ntpd", "help": "ntpd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "od", "kind": "APPLET", "main": "od", "help": "od", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "openvt", "kind": "APPLET", "main": "openvt", "help": "openvt", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "partprobe", "kind": "APPLET_NOEXEC", "main": "partprobe", "help": "partprobe", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "passwd", "kind": "APPLET", "main": "passwd", "help": "passwd", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_REQUIRE"},
    {"name": "paste", "kind": "APPLET_NOEXEC", "main": "paste", "help": "paste", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "patch", "kind": "APPLET", "main": "patch", "help": "patch", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pgrep", "kind": "APPLET_ODDNAME", "main": "pgrep", "help": "pgrep", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pidof", "kind": "APPLET", "main": "pidof", "help": "pidof", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ping", "kind": "APPLET", "main": "ping", "help": "ping", "loc": "BB_DIR_BIN", "suid": "BB_SUID_MAYBE"},
    {"name": "ping6", "kind": "APPLET", "main": "ping6", "help": "ping6", "loc": "BB_DIR_BIN", "suid": "BB_SUID_MAYBE"},
    {"name": "pipe_progress", "kind": "APPLET", "main": "pipe_progress", "help": "pipe_progress", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pivot_root", "kind": "APPLET_NOFORK", "main": "pivot_root", "help": "pivot_root", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "pkill", "kind": "APPLET_ODDNAME", "main": "pgrep", "help": "pkill", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pmap", "kind": "APPLET", "main": "pmap", "help": "pmap", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "popmaildir", "kind": "APPLET", "main": "popmaildir", "help": "popmaildir", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "poweroff", "kind": "APPLET_ODDNAME", "main": "halt", "help": "poweroff", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "powertop", "kind": "APPLET", "main": "powertop", "help": "powertop", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "printenv", "kind": "APPLET_NOFORK", "main": "printenv", "help": "printenv", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "printf", "kind": "APPLET_NOFORK", "main": "printf", "help": "printf", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ps", "kind": "APPLET_NOEXEC", "main": "ps", "help": "ps", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pscan", "kind": "APPLET", "main": "pscan", "help": "pscan", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pstree", "kind": "APPLET_NOEXEC", "main": "pstree", "help": "pstree", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pwd", "kind": "APPLET_NOFORK", "main": "pwd", "help": "pwd", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "pwdx", "kind": "APPLET_NOFORK", "main": "pwdx", "help": "pwdx", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "raidautorun", "kind": "APPLET_NOEXEC", "main": "raidautorun", "help": "raidautorun", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "rdate", "kind": "APPLET", "main": "rdate", "help": "rdate", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "rdev", "kind": "APPLET_NOEXEC", "main": "rdev", "help": "rdev", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "readahead", "kind": "APPLET", "main": "readahead", "help": "readahead", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "readlink", "kind": "APPLET_NOFORK", "main": "readlink", "help": "readlink", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "readprofile", "kind": "APPLET", "main": "readprofile", "help": "readprofile", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "realpath", "kind": "APPLET_NOFORK", "main": "realpath", "help": "realpath", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "reboot", "kind": "APPLET_ODDNAME", "main": "halt", "help": "reboot", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "reformime", "kind": "APPLET", "main": "reformime", "help": "reformime", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "remove-shell", "kind": "APPLET_NOEXEC", "main": "add_remove_shell", "help": "remove_shell", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "renice", "kind": "APPLET_NOEXEC", "main": "renice", "help": "renice", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "reset", "kind": "APPLET_NOEXEC", "main": "reset", "help": "reset", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "resize", "kind": "APPLET_NOEXEC", "main": "resize", "help": "resize", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "resume", "kind": "APPLET_NOEXEC", "main": "resume", "help": "resume", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rev", "kind": "APPLET", "main": "rev", "help": "rev", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rm", "kind": "APPLET_NOEXEC", "main": "rm", "help": "rm", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rmdir", "kind": "APPLET_NOFORK", "main": "rmdir", "help": "rmdir", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rmmod", "kind": "APPLET_NOEXEC", "main": "modprobe", "help": "rmmod", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "route", "kind": "APPLET", "main": "route", "help": "route", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "rpm", "kind": "APPLET", "main": "rpm", "help": "rpm", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rpm2cpio", "kind": "APPLET", "main": "rpm2cpio", "help": "rpm2cpio", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rtcwake", "kind": "APPLET", "main": "rtcwake", "help": "rtcwake", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "run-init", "kind": "APPLET_ODDNAME", "main": "switch_root", "help": "run_init", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "run-parts", "kind": "APPLET_ODDNAME", "main": "run_parts", "help": "run_parts", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "runlevel", "kind": "APPLET_NOEXEC", "main": "runlevel", "help": "runlevel", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "runsv", "kind": "APPLET", "main": "runsv", "help": "runsv", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "runsvdir", "kind": "APPLET", "main": "runsvdir", "help": "runsvdir", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "rx", "kind": "APPLET", "main": "rx", "help": "rx", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "script", "kind": "APPLET", "main": "script", "help": "script", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "scriptreplay", "kind": "APPLET", "main": "scriptreplay", "help": "scriptreplay", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sed", "kind": "APPLET", "main": "sed", "help": "sed", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "seedrng", "kind": "APPLET", "main": "seedrng", "help": "seedrng", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "sendmail", "kind": "APPLET", "main": "sendmail", "help": "sendmail", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "seq", "kind": "APPLET_NOEXEC", "main": "seq", "help": "seq", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setarch", "kind": "APPLET_NOEXEC", "main": "setarch", "help": "setarch", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setconsole", "kind": "APPLET_NOEXEC", "main": "setconsole", "help": "setconsole", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "setfattr", "kind": "APPLET_NOEXEC", "main": "setfattr", "help": "setfattr", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setfont", "kind": "APPLET_NOEXEC", "main": "setfont", "help": "setfont", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "setkeycodes", "kind": "APPLET_NOEXEC", "main": "setkeycodes", "help": "setkeycodes", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setlogcons", "kind": "APPLET_NOEXEC", "main": "setlogcons", "help": "setlogcons", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "setpriv", "kind": "APPLET", "main": "setpriv", "help": "setpriv", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setserial", "kind": "APPLET_NOEXEC", "main": "setserial", "help": "setserial", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setsid", "kind": "APPLET", "main": "setsid", "help": "setsid", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "setuidgid", "kind": "APPLET_NOEXEC", "main": "chpst", "help": "setuidgid", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sha1sum", "kind": "APPLET_NOEXEC", "main": "md5_sha1_sum", "help": "sha1sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sha256sum", "kind": "APPLET_NOEXEC", "main": "md5_sha1_sum", "help": "sha256sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sha384sum", "kind": "APPLET_NOEXEC", "main": "md5_sha1_sum", "help": "sha384sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sha3sum", "kind": "APPLET_NOEXEC", "main": "md5_sha1_sum", "help": "sha3sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sha512sum", "kind": "APPLET_NOEXEC", "main": "md5_sha1_sum", "help": "sha512sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "showkey", "kind": "APPLET", "main": "showkey", "help": "showkey", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "shred", "kind": "APPLET", "main": "shred", "help": "shred", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "shuf", "kind": "APPLET_NOEXEC", "main": "shuf", "help": "shuf", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "slattach", "kind": "APPLET", "main": "slattach", "help": "slattach", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "sleep", "kind": "APPLET", "main": "sleep", "help": "sleep", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "smemcap", "kind": "APPLET", "main": "smemcap", "help": "smemcap", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "softlimit", "kind": "APPLET_NOEXEC", "main": "chpst", "help": "softlimit", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sort", "kind": "APPLET_NOEXEC", "main": "sort", "help": "sort", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "split", "kind": "APPLET", "main": "split", "help": "split", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ssl_client", "kind": "APPLET", "main": "ssl_client", "help": "ssl_client", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ssl_server", "kind": "APPLET", "main": "ssl_server", "help": "ssl_server", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "start-stop-daemon", "kind": "APPLET_ODDNAME", "main": "start_stop_daemon", "help": "start_stop_daemon", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "stat", "kind": "APPLET_NOEXEC", "main": "stat", "help": "stat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "strings", "kind": "APPLET", "main": "strings", "help": "strings", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "stty", "kind": "APPLET_NOEXEC", "main": "stty", "help": "stty", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "su", "kind": "APPLET", "main": "su", "help": "su", "loc": "BB_DIR_BIN", "suid": "BB_SUID_REQUIRE"},
    {"name": "sulogin", "kind": "APPLET_NOEXEC", "main": "sulogin", "help": "sulogin", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "sum", "kind": "APPLET", "main": "sum", "help": "sum", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sv", "kind": "APPLET_NOEXEC", "main": "sv", "help": "sv", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "svc", "kind": "APPLET_NOEXEC", "main": "svc", "help": "svc", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "svlogd", "kind": "APPLET", "main": "svlogd", "help": "svlogd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "svok", "kind": "APPLET_NOEXEC", "main": "svok", "help": "svok", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "swapoff", "kind": "APPLET_ODDNAME", "main": "swap_on_off", "help": "swapoff", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "swapon", "kind": "APPLET_ODDNAME", "main": "swap_on_off", "help": "swapon", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "switch_root", "kind": "APPLET", "main": "switch_root", "help": "switch_root", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "sync", "kind": "APPLET_NOFORK", "main": "sync", "help": "sync", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "sysctl", "kind": "APPLET_NOEXEC", "main": "sysctl", "help": "sysctl", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "syslogd", "kind": "APPLET", "main": "syslogd", "help": "syslogd", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "tac", "kind": "APPLET_NOEXEC", "main": "tac", "help": "tac", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tail", "kind": "APPLET", "main": "tail", "help": "tail", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tar", "kind": "APPLET", "main": "tar", "help": "tar", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "taskset", "kind": "APPLET_NOEXEC", "main": "taskset", "help": "taskset", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tcpsvd", "kind": "APPLET_ODDNAME", "main": "tcpudpsvd", "help": "tcpsvd", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tee", "kind": "APPLET", "main": "tee", "help": "tee", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "telnet", "kind": "APPLET", "main": "telnet", "help": "telnet", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "telnetd", "kind": "APPLET", "main": "telnetd", "help": "telnetd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "test", "kind": "APPLET_NOFORK", "main": "test", "help": "test", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tftp", "kind": "APPLET", "main": "tftp", "help": "tftp", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tftpd", "kind": "APPLET", "main": "tftpd", "help": "tftpd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "time", "kind": "APPLET", "main": "time", "help": "time", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "timeout", "kind": "APPLET", "main": "timeout", "help": "timeout", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "top", "kind": "APPLET", "main": "top", "help": "top", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "touch", "kind": "APPLET_NOFORK", "main": "touch", "help": "touch", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tr", "kind": "APPLET", "main": "tr", "help": "tr", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "traceroute", "kind": "APPLET", "main": "traceroute", "help": "traceroute", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_MAYBE"},
    {"name": "traceroute6", "kind": "APPLET", "main": "traceroute6", "help": "traceroute6", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_MAYBE"},
    {"name": "tree", "kind": "APPLET", "main": "tree", "help": "tree", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "true", "kind": "APPLET_NOFORK", "main": "true", "help": "true", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "truncate", "kind": "APPLET_NOFORK", "main": "truncate", "help": "truncate", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ts", "kind": "APPLET", "main": "ts", "help": "ts", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tsort", "kind": "APPLET", "main": "tsort", "help": "tsort", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tty", "kind": "APPLET_NOFORK", "main": "tty", "help": "tty", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "ttysize", "kind": "APPLET_NOFORK", "main": "ttysize", "help": "ttysize", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "tunctl", "kind": "APPLET_NOEXEC", "main": "tunctl", "help": "tunctl", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubiattach", "kind": "APPLET_ODDNAME", "main": "ubi_tools", "help": "ubiattach", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubidetach", "kind": "APPLET_ODDNAME", "main": "ubi_tools", "help": "ubidetach", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubimkvol", "kind": "APPLET_ODDNAME", "main": "ubi_tools", "help": "ubimkvol", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubirename", "kind": "APPLET", "main": "ubirename", "help": "ubirename", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubirmvol", "kind": "APPLET_ODDNAME", "main": "ubi_tools", "help": "ubirmvol", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubirsvol", "kind": "APPLET_ODDNAME", "main": "ubi_tools", "help": "ubirsvol", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "ubiupdatevol", "kind": "APPLET_ODDNAME", "main": "ubi_tools", "help": "ubiupdatevol", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "udhcpc", "kind": "APPLET", "main": "udhcpc", "help": "udhcpc", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "udhcpc6", "kind": "APPLET", "main": "udhcpc6", "help": "udhcpc6", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "udhcpd", "kind": "APPLET", "main": "udhcpd", "help": "udhcpd", "loc": "BB_DIR_USR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "udpsvd", "kind": "APPLET_ODDNAME", "main": "tcpudpsvd", "help": "udpsvd", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uevent", "kind": "APPLET", "main": "uevent", "help": "uevent", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "umount", "kind": "APPLET_NOEXEC", "main": "umount", "help": "umount", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uname", "kind": "APPLET_NOFORK", "main": "uname", "help": "uname", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unexpand", "kind": "APPLET_ODDNAME", "main": "expand", "help": "unexpand", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uniq", "kind": "APPLET", "main": "uniq", "help": "uniq", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unix2dos", "kind": "APPLET_NOEXEC", "main": "dos2unix", "help": "unix2dos", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unlink", "kind": "APPLET_NOFORK", "main": "unlink", "help": "unlink", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unlzma", "kind": "APPLET", "main": "unlzma", "help": "unlzma", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unshare", "kind": "APPLET", "main": "unshare", "help": "unshare", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unxz", "kind": "APPLET", "main": "unxz", "help": "unxz", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "unzip", "kind": "APPLET", "main": "unzip", "help": "unzip", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uptime", "kind": "APPLET_NOEXEC", "main": "uptime", "help": "uptime", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "users", "kind": "APPLET_NOEXEC", "main": "who", "help": "users", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "usleep", "kind": "APPLET_NOFORK", "main": "usleep", "help": "usleep", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uudecode", "kind": "APPLET", "main": "uudecode", "help": "uudecode", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uuencode", "kind": "APPLET", "main": "uuencode", "help": "uuencode", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "uuidgen", "kind": "APPLET_NOFORK", "main": "uuidgen", "help": "uuidgen", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "vconfig", "kind": "APPLET_NOEXEC", "main": "vconfig", "help": "vconfig", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "vi", "kind": "APPLET", "main": "vi", "help": "vi", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "vlock", "kind": "APPLET", "main": "vlock", "help": "vlock", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_REQUIRE"},
    {"name": "vmstat", "kind": "APPLET", "main": "vmstat", "help": "vmstat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "volname", "kind": "APPLET", "main": "volname", "help": "volname", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "w", "kind": "APPLET_NOEXEC", "main": "who", "help": "w", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "wall", "kind": "APPLET", "main": "wall", "help": "wall", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_REQUIRE"},
    {"name": "watch", "kind": "APPLET", "main": "watch", "help": "watch", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "watchdog", "kind": "APPLET", "main": "watchdog", "help": "watchdog", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
    {"name": "wc", "kind": "APPLET", "main": "wc", "help": "wc", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "wget", "kind": "APPLET", "main": "wget", "help": "wget", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "which", "kind": "APPLET_NOFORK", "main": "which", "help": "which", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "who", "kind": "APPLET_NOEXEC", "main": "who", "help": "who", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "whoami", "kind": "APPLET_NOFORK", "main": "whoami", "help": "whoami", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "whois", "kind": "APPLET", "main": "whois", "help": "whois", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "xargs", "kind": "APPLET_NOEXEC", "main": "xargs", "help": "xargs", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "xxd", "kind": "APPLET_NOEXEC", "main": "xxd", "help": "xxd", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "xz", "kind": "APPLET_ODDNAME", "main": "unxz", "help": "xz", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "xzcat", "kind": "APPLET_ODDNAME", "main": "unxz", "help": "xzcat", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "yes", "kind": "APPLET_NOEXEC", "main": "yes", "help": "yes", "loc": "BB_DIR_USR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "zcat", "kind": "APPLET_ODDNAME", "main": "gunzip", "help": "zcat", "loc": "BB_DIR_BIN", "suid": "BB_SUID_DROP"},
    {"name": "zcip", "kind": "APPLET", "main": "zcip", "help": "zcip", "loc": "BB_DIR_SBIN", "suid": "BB_SUID_DROP"},
]

_ALLOWED_KINDS = [
    "APPLET",
    "APPLET_ODDNAME",
    "APPLET_NOEXEC",
    "APPLET_NOFORK",
    "APPLET_SCRIPTED",
]
_ALLOWED_LOCS = [
    "BB_DIR_ROOT",
    "BB_DIR_BIN",
    "BB_DIR_SBIN",
    "BB_DIR_USR_BIN",
    "BB_DIR_USR_SBIN",
]
_ALLOWED_SUID = [
    "BB_SUID_DROP",
    "BB_SUID_MAYBE",
    "BB_SUID_REQUIRE",
]
_FIELDS = ["name", "kind", "main", "help", "loc", "suid"]
_RESERVED_NAMES = ["sh", "busybox"]

_LOC_NUMBERS = {
    "BB_DIR_ROOT": 0,
    "BB_DIR_BIN": 1,
    "BB_DIR_SBIN": 2,
    "BB_DIR_USR_BIN": 3,
    "BB_DIR_USR_SBIN": 4,
}
_HEX_DIGITS = "0123456789abcdef"
_SUID_NUMBERS = {
    "BB_SUID_DROP": 0,
    "BB_SUID_MAYBE": 1,
    "BB_SUID_REQUIRE": 2,
}
_LOWER = "abcdefghijklmnopqrstuvwxyz"
_UPPER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
_DIGITS = "0123456789"

def _is_ascii_alnum(ch):
    return ch in _LOWER or ch in _UPPER or ch in _DIGITS

def _is_c_identifier(value):
    if value == "":
        return False
    first = value[0]
    if not (first in _LOWER or first in _UPPER or first == "_"):
        return False
    for ch in value[1:].elems():
        if not (_is_ascii_alnum(ch) or ch == "_"):
            return False
    return True

def _validate(entries):
    if type(entries) != "list":
        fail("third_party/busybox/applets.bzl: APPLETS must be a list")
    if len(entries) == 0:
        fail("third_party/busybox/applets.bzl: APPLETS must not be empty")
    previous = None
    seen = {}
    for entry in entries:
        if type(entry) != "dict":
            fail("third_party/busybox/applets.bzl: every applet must be a dict")
        for field in _FIELDS:
            if field not in entry:
                fail("third_party/busybox/applets.bzl: applet missing %r: %r" % (field, entry))
            if type(entry[field]) != "string" or entry[field] == "":
                fail("third_party/busybox/applets.bzl: applet field %r must be a non-empty string: %r" % (field, entry))
        name = entry["name"]
        if name in seen:
            fail("third_party/busybox/applets.bzl: duplicate applet name %r" % name)
        if previous != None and name <= previous:
            fail("third_party/busybox/applets.bzl: APPLETS must be sorted bytewise by name; %r follows %r" % (name, previous))
        seen[name] = True
        previous = name
        if name in _RESERVED_NAMES:
            fail("third_party/busybox/applets.bzl: reserved applet name %r must not be enabled" % name)
        if "\"" in name or "\\" in name:
            fail("third_party/busybox/applets.bzl: applet name %r contains an unsafe character" % name)
        if entry["kind"] not in _ALLOWED_KINDS:
            fail("third_party/busybox/applets.bzl: applet %r has unknown kind %r" % (name, entry["kind"]))
        if entry["loc"] not in _ALLOWED_LOCS:
            fail("third_party/busybox/applets.bzl: applet %r has unknown loc %r" % (name, entry["loc"]))
        if entry["suid"] not in _ALLOWED_SUID:
            fail("third_party/busybox/applets.bzl: applet %r has unknown suid %r" % (name, entry["suid"]))
        if not _is_c_identifier(entry["main"]):
            fail("third_party/busybox/applets.bzl: applet %r has non-C-identifier main %r" % (name, entry["main"]))
        if not _is_c_identifier(entry["help"]):
            fail("third_party/busybox/applets.bzl: applet %r has non-C-identifier help %r" % (name, entry["help"]))

def applet_names(entries):
    """Returns the sorted applet names."""
    _validate(entries)
    return [entry["name"] for entry in entries]

def features_from_autoconf(autoconf_text):
    """Derives the applet-table feature flags from an autoconf.h text."""
    def enabled(config_name):
        needle = "CONFIG_" + config_name
        for line in autoconf_text.splitlines():
            fields = [field for field in line.split(" ") if field != ""]
            if len(fields) >= 3 and fields[0] == "#define" and fields[1] == needle and fields[2] == "1":
                return True
        return False

    return {
        "FEATURE_SUID": enabled("FEATURE_SUID"),
        "FEATURE_INSTALLER": enabled("FEATURE_INSTALLER"),
        "PREFER_APPLETS": enabled("FEATURE_PREFER_APPLETS"),
        "SH_STANDALONE": enabled("FEATURE_SH_STANDALONE"),
        "SH_NOFORK": enabled("FEATURE_SH_NOFORK"),
    }

_APPLETS_H_PREAMBLE = """/* DO NOT EDIT. This file is generated from applets.bzl. */
/* vi: set sw=4 ts=4: */
/*
 * applets.h - a listing of all busybox applets.
 *
 * If you write a new applet, you need to add an entry to this list to make
 * busybox aware of it.
 */

/*
name  - applet name as it is typed on command line
help  - applet name, converted to C (ether-wake: help = ether_wake)
main  - corresponding <applet>_main to call (bzcat: main = bunzip2)
l     - location to install link to: [/usr]/[s]bin
s     - suid type:
        BB_SUID_REQUIRE: will complain if busybox isn't suid
        and is run by non-root (applet_main() will not be called at all)
        BB_SUID_DROP: will drop suid prior to applet_main()
        BB_SUID_MAYBE: neither of the above
        (every instance of BB_SUID_REQUIRE and BB_SUID_MAYBE
        needs to be justified in comment)
        NB: please update FEATURE_SUID help text whenever you add/remove
        BB_SUID_REQUIRE or BB_SUID_MAYBE applet.
*/

#if defined(PROTOTYPES)
# define APPLET(name,l,s)                    int name##_main(int argc, char **argv) MAIN_EXTERNALLY_VISIBLE;
# define APPLET_ODDNAME(name,main,l,s,help)  int main##_main(int argc, char **argv) MAIN_EXTERNALLY_VISIBLE;
# define APPLET_NOEXEC(name,main,l,s,help)   int main##_main(int argc, char **argv) MAIN_EXTERNALLY_VISIBLE;
# define APPLET_NOFORK(name,main,l,s,help)   int main##_main(int argc, char **argv) MAIN_EXTERNALLY_VISIBLE;
# define APPLET_SCRIPTED(name,main,l,s,help)

#elif defined(NAME_MAIN)
# define APPLET(name,l,s)                    name name##_main
# define APPLET_ODDNAME(name,main,l,s,help)  name main##_main
# define APPLET_NOEXEC(name,main,l,s,help)   name main##_main
# define APPLET_NOFORK(name,main,l,s,help)   name main##_main
# define APPLET_SCRIPTED(name,main,l,s,help) name scripted_main

#elif defined(MAKE_USAGE) && ENABLE_FEATURE_VERBOSE_USAGE
# define APPLET(name,l,s)                    MAKE_USAGE(#name, name##_trivial_usage name##_full_usage)
# define APPLET_ODDNAME(name,main,l,s,help)  MAKE_USAGE(#name, help##_trivial_usage help##_full_usage)
# define APPLET_NOEXEC(name,main,l,s,help)   MAKE_USAGE(#name, help##_trivial_usage help##_full_usage)
# define APPLET_NOFORK(name,main,l,s,help)   MAKE_USAGE(#name, help##_trivial_usage help##_full_usage)
# define APPLET_SCRIPTED(name,main,l,s,help) MAKE_USAGE(#name, help##_trivial_usage help##_full_usage)

#elif defined(MAKE_USAGE) && !ENABLE_FEATURE_VERBOSE_USAGE
# define APPLET(name,l,s)                    MAKE_USAGE(#name, name##_trivial_usage)
# define APPLET_ODDNAME(name,main,l,s,help)  MAKE_USAGE(#name, help##_trivial_usage)
# define APPLET_NOEXEC(name,main,l,s,help)   MAKE_USAGE(#name, help##_trivial_usage)
# define APPLET_NOFORK(name,main,l,s,help)   MAKE_USAGE(#name, help##_trivial_usage)
# define APPLET_SCRIPTED(name,main,l,s,help) MAKE_USAGE(#name, help##_trivial_usage)

#elif defined(MAKE_LINKS)
# define APPLET(name,l,c)                    LINK l name
# define APPLET_ODDNAME(name,main,l,s,help)  LINK l name
# define APPLET_NOEXEC(name,main,l,s,help)   LINK l name
# define APPLET_NOFORK(name,main,l,s,help)   LINK l name
# define APPLET_SCRIPTED(name,main,l,s,help) LINK l name

#elif defined(MAKE_SUID)
# define APPLET(name,l,s)                    SUID s l name
# define APPLET_ODDNAME(name,main,l,s,help)  SUID s l name
# define APPLET_NOEXEC(name,main,l,s,help)   SUID s l name
# define APPLET_NOFORK(name,main,l,s,help)   SUID s l name
# define APPLET_SCRIPTED(name,main,l,s,help) SUID s l name

#elif defined(MAKE_SCRIPTS)
# define APPLET(name,l,s)
# define APPLET_ODDNAME(name,main,l,s,help)
# define APPLET_NOEXEC(name,main,l,s,help)
# define APPLET_NOFORK(name,main,l,s,help)
# define APPLET_SCRIPTED(name,main,l,s,help) SCRIPT name

#else
  static struct bb_applet applets[] = { /*    name, main, location, need_suid */
# define APPLET(name,l,s)                    { #name, #name, l, s },
# define APPLET_ODDNAME(name,main,l,s,help)  { #name, #main, l, s },
# define APPLET_NOEXEC(name,main,l,s,help)   { #name, #main, l, s, 1 },
# define APPLET_NOFORK(name,main,l,s,help)   { #name, #main, l, s, 1, 1 },
# define APPLET_SCRIPTED(name,main,l,s,help) { #name, #main, l, s },
#endif

#if ENABLE_INSTALL_NO_USR
# define BB_DIR_USR_BIN BB_DIR_BIN
# define BB_DIR_USR_SBIN BB_DIR_SBIN
#endif

"""

_APPLETS_H_TRAILER = """#if !defined(PROTOTYPES) && !defined(NAME_MAIN) && !defined(MAKE_USAGE) \
	&& !defined(MAKE_LINKS) && !defined(MAKE_SUID)
};
#endif

#undef APPLET
#undef APPLET_ODDNAME
#undef APPLET_NOEXEC
#undef APPLET_NOFORK
#undef APPLET_SCRIPTED
"""

def render_applets_h(entries):
    """Renders include/applets.h for the enabled applet set."""
    _validate(entries)
    lines = [_APPLETS_H_PREAMBLE]
    for entry in entries:
        kind = entry["kind"]
        if kind == "APPLET":
            lines.append("APPLET(%s, %s, %s)\n" % (entry["name"], entry["loc"], entry["suid"]))
        else:
            lines.append("%s(%s, %s, %s, %s, %s)\n" % (
                kind,
                entry["name"],
                entry["main"],
                entry["loc"],
                entry["suid"],
                entry["help"],
            ))
    lines.append(_APPLETS_H_TRAILER)
    return "".join(lines)

def _known_appname_offsets(count):
    if count < 32:
        return 0
    if count < 128:
        return 4
    return 8

def _hex_byte(value):
    return "0x" + _HEX_DIGITS[value // 16] + _HEX_DIGITS[value % 16]

def _pack_values(values, bits_per_value, values_per_byte):
    lines = []
    slot_base = 1
    for _ in range(bits_per_value):
        slot_base = slot_base * 2
    for start in range(0, len(values), values_per_byte):
        packed = 0
        scale = 1
        for slot in range(values_per_byte):
            index = start + slot
            if index < len(values):
                packed = packed + values[index] * scale
            scale = scale * slot_base
        lines.append(_hex_byte(packed) + ",\n")
    return "".join(lines)

def render_applet_tables_h(entries, features):
    """Renders include/applet_tables.h byte-compatible with applet_tables.c."""
    _validate(entries)
    for key in ["FEATURE_SUID", "FEATURE_INSTALLER", "PREFER_APPLETS", "SH_STANDALONE", "SH_NOFORK"]:
        if key not in features:
            fail("third_party/busybox/applets.bzl: features missing %r" % key)

    names = [entry["name"] for entry in entries]
    count = len(names)
    offsets = _known_appname_offsets(count)

    out = ["/* This is a generated file, don't edit */\n\n"]
    out.append("#define NUM_APPLETS %d\n" % count)
    out.append("#define KNOWN_APPNAME_OFFSETS %d\n\n" % offsets)

    if offsets > 0:
        indexes = [i * count // offsets for i in range(offsets)]
        nameofs = []
        offset = 0
        for i in range(count):
            if i in indexes:
                nameofs.append(offset)
            offset += len(names[i]) + 1
        if offset > 0xffff:
            fail("third_party/busybox/applets.bzl: applet name table exceeds 16 bits")
        out.append("const uint16_t applet_nameofs[] ALIGN2 = {\n")
        for value in nameofs[1:]:
            out.append("%d,\n" % value)
        out.append("};\n\n")

    out.append("const char applet_names[] ALIGN1 = \"\"\n")
    for name in names:
        out.append("\"%s\" \"\\0\"\n" % name)
    out.append(";\n\n")

    for i in range(count):
        if _is_c_identifier(names[i]):
            out.append("#define APPLET_NO_%s %d\n" % (names[i], i))
    out.append("\n")

    out.append("#ifndef SKIP_applet_main\n")
    out.append("int (*const applet_main[])(int argc, char **argv) = {\n")
    for entry in entries:
        out.append("%s_main,\n" % entry["main"])
    out.append("};\n#endif\n\n")

    if features["PREFER_APPLETS"] or features["SH_STANDALONE"] or features["SH_NOFORK"]:
        flags = []
        for entry in entries:
            value = 0
            if entry["kind"] == "APPLET_NOFORK":
                value = 1
            elif entry["kind"] == "APPLET_NOEXEC":
                value = 2
            flags.append(value)
        out.append("const uint8_t applet_flags[] ALIGN1 = {\n")
        out.append(_pack_values(flags, 2, 4))
        out.append("};\n\n")

    if features["FEATURE_SUID"]:
        out.append("const uint8_t applet_suid[] ALIGN1 = {\n")
        out.append(_pack_values([_SUID_NUMBERS[entry["suid"]] for entry in entries], 2, 4))
        out.append("};\n\n")

    if features["FEATURE_INSTALLER"]:
        out.append("const uint8_t applet_install_loc[] ALIGN1 = {\n")
        out.append(_pack_values([_LOC_NUMBERS[entry["loc"]] for entry in entries], 4, 2))
        out.append("};\n")
    return "".join(out)

def render_num_applets_h(entries):
    """Renders include/NUM_APPLETS.h."""
    _validate(entries)
    return "#define NUM_APPLETS %d\n" % len(entries)
