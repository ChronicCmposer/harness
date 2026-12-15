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
