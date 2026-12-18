#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <unistd.h>

extern char **environ;

#define OPENCODE_SHELL_DEFAULT_NICE 19

static int parse_nice(const char *value, int *out) {
    if (value == NULL || value[0] == '\0') {
        *out = OPENCODE_SHELL_DEFAULT_NICE;
        return 0;
    }
    int nice_value = 0;
    for (const char *cursor = value; *cursor != '\0'; ++cursor) {
        if (*cursor < '0' || *cursor > '9') {
            return -1;
        }
        nice_value = nice_value * 10 + (*cursor - '0');
        if (nice_value > OPENCODE_SHELL_DEFAULT_NICE) {
            return -1;
        }
    }
    *out = nice_value;
    return 0;
}

static void write_stderr(const char *text, size_t length) {
    (void)write(2, text, length);
}

int main(int argc, char **argv) {
    (void)argc;

    const char *raw = getenv("OPENCODE_BASH_NICE");
    int nice_value = OPENCODE_SHELL_DEFAULT_NICE;
    if (parse_nice(raw, &nice_value) != 0) {
        static const char prefix[] =
            "opencode-shell: invalid OPENCODE_BASH_NICE (expected integer 0..19): ";
        write_stderr(prefix, sizeof(prefix) - 1);
        if (raw != NULL) {
            write_stderr(raw, strlen(raw));
        }
        write_stderr("\n", 1);
        _exit(2);
    }

    if (nice_value != 0) {
        if (setpriority(PRIO_PROCESS, 0, nice_value) != 0) {
            int saved_errno = errno;
            static const char prefix[] = "opencode-shell: setpriority failed: ";
            write_stderr(prefix, sizeof(prefix) - 1);
            const char *reason = strerror(saved_errno);
            write_stderr(reason, strlen(reason));
            write_stderr("\n", 1);
            _exit(1);
        }
    }

    execve("/bin/bash", argv, environ);

    static const char failure[] = "opencode-shell: execve /bin/bash failed\n";
    write_stderr(failure, sizeof(failure) - 1);
    _exit(127);
}
