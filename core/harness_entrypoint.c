/*
 * PID 1 replacement for the deepseek-harness image.
 *
 * The contract fixes the exec path: this process must become /bin/harness and
 * hand it the container's argv and environment unchanged. Before that, write
 * the optional NativeLink rc fragment derived from the container environment.
 * If execve fails there is nothing left to run, so report one line on stderr and
 * exit 127 rather than returning a misleading success.
 */
#include "entrypoint_common.h"

#include <unistd.h>

int main(int argc, char **argv, char **envp) {
    static const char failure[] =
        "harness_entrypoint: execve /bin/harness failed\n";

    (void)argc;
    write_nativelink_bazelrc();
    execve("/bin/harness", argv, envp);

    (void)write(2, failure, sizeof(failure) - 1);
    _exit(127);
}
