#include "entrypoint_common.h"

#include <unistd.h>

int main(int argc, char **argv, char **envp) {
    static const char failure[] =
        "harness_entrypoint: execve /bin/harness failed\n";

    (void)argc;
    write_nativelink_bazelrc();

    return run_entrypoint_supervisor(
        "/bin/harness",
        argv,
        envp,
        failure
    );
}
