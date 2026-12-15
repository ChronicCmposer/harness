#ifndef CORE_ENTRYPOINT_COMMON_H_
#define CORE_ENTRYPOINT_COMMON_H_

#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>

static void write_nativelink_bazelrc(void) {
    const char *host = getenv("NATIVELINK_HOST");
    const char *port = getenv("NATIVELINK_PORT");
    const char *generated = "/root/.bazelrc.remote";
    if (host == NULL || host[0] == '\0' || port == NULL || port[0] == '\0') {

        (void)unlink(generated);
        return;
    }

    const char *scheme = getenv("NATIVELINK_SCHEME");
    if (scheme == NULL || scheme[0] == '\0') {
        scheme = "grpc";
    }

    static const char warning[] =
        "entrypoint: cannot write /root/.bazelrc.remote; "
        "NativeLink remote cache/execution disabled\n";

    FILE *rc = fopen(generated, "w");
    if (rc == NULL) {
        (void)write(2, warning, sizeof(warning) - 1);
        return;
    }

    int wrote = fprintf(rc, "build --remote_cache=%s://%s:%s\n", scheme, host, port) >= 0;
    wrote = fprintf(rc, "build --remote_executor=%s://%s:%s\n", scheme, host, port) >= 0
        && wrote;
    int closed = fclose(rc) == 0;
    if (!wrote || !closed) {
        (void)unlink(generated);
        (void)write(2, warning, sizeof(warning) - 1);
    }
}
#endif
