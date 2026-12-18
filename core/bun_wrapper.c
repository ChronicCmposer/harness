#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern char **environ;

static void write_stderr(const char *text, size_t length) {
    (void)write(2, text, length);
}

int main(int argc, char **argv) {
    (void)argc;

    if (setenv("BUN_BE_BUN", "1", 1) != 0) {
        static const char failure[] = "bun: setenv BUN_BE_BUN failed\n";
        write_stderr(failure, sizeof(failure) - 1);
        _exit(1);
    }

    execve("/bin/opencode", argv, environ);

    static const char failure[] = "bun: execve /bin/opencode failed\n";
    write_stderr(failure, sizeof(failure) - 1);
    _exit(127);
}
