/* Committed build flags for the hermetic static-musl Bazel build.

   The upstream build passes these on the compiler command line. Keeping them
   in a header avoids shell-quoting them in the generated BUILD's copts. */
#if !defined (BASH_BUILDFLAGS_H)
#define BASH_BUILDFLAGS_H

#define PROGRAM "bash"
#define PACKAGE "bash"
#define CONF_HOSTTYPE "aarch64"
#define CONF_OSTYPE "linux-gnu"
#define CONF_MACHTYPE "aarch64-unknown-linux-gnu"
#define CONF_VENDOR "unknown"
#define LOCALEDIR "/usr/share/locale"

#endif /* BASH_BUILDFLAGS_H */
