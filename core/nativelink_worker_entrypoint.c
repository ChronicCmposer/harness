#include <errno.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

extern char **environ;

#define NATIVELINK_WORKER_NICE 10

static void write_stderr(const char *text, size_t length) {
    (void)write(2, text, length);
}

static void write_failure(const char *prefix, const char *detail) {
    static const char separator[] = ": ";
    static const char newline[] = "\n";
    write_stderr(prefix, strlen(prefix));
    if (detail != NULL) {
        write_stderr(separator, sizeof(separator) - 1);
        write_stderr(detail, strlen(detail));
    }
    write_stderr(newline, sizeof(newline) - 1);
}

int main(int argc, char **argv) {
    if (argc < 2) {
        write_failure("nativelink_worker_entrypoint: missing command", NULL);
        _exit(2);
    }

    if (setpriority(PRIO_PROCESS, 0, NATIVELINK_WORKER_NICE) != 0) {
        int saved_errno = errno;
        write_failure(
            "nativelink_worker_entrypoint: setpriority failed",
            strerror(saved_errno)
        );
        _exit(1);
    }

    execvp(argv[1], &argv[1]);

    int saved_errno = errno;
    write_failure(
        "nativelink_worker_entrypoint: exec failed",
        strerror(saved_errno)
    );
    _exit(127);
}
