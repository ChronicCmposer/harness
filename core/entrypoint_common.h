#ifndef CORE_ENTRYPOINT_COMMON_H_
#define CORE_ENTRYPOINT_COMMON_H_

#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef __linux__
#include <sys/prctl.h>
#endif
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

static volatile sig_atomic_t _entrypoint_child_pid = -1;

static void _entrypoint_forward_signal(int signal_number) {
    pid_t child = (pid_t)_entrypoint_child_pid;
    if (child > 0) {
        (void)kill(child, signal_number);
    }
}

static int _entrypoint_exit_status(int status) {
    if (WIFEXITED(status)) {
        return WEXITSTATUS(status);
    }
    if (WIFSIGNALED(status)) {
        return 128 + WTERMSIG(status);
    }
    return 1;
}

static int run_entrypoint_supervisor(
    const char *path,
    char *const argv[],
    char *const envp[],
    const char *failure
) {
    // PID 1 (or a subreaper) must reap adopted orphans, including exited
    // daemonized processes such as a Bazel server.
#ifdef __linux__
    (void)prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
#endif

    sigset_t blocked;
    sigset_t original;
    sigemptyset(&blocked);
    sigaddset(&blocked, SIGINT);
    sigaddset(&blocked, SIGTERM);
    sigaddset(&blocked, SIGHUP);
    sigaddset(&blocked, SIGQUIT);
    (void)sigprocmask(SIG_BLOCK, &blocked, &original);

    pid_t child = fork();
    if (child < 0) {
        (void)sigprocmask(SIG_SETMASK, &original, NULL);
        (void)write(2, failure, strlen(failure));
        return 127;
    }
    if (child == 0) {
        (void)sigprocmask(SIG_SETMASK, &original, NULL);
        execve(path, argv, envp);
        (void)write(2, failure, strlen(failure));
        _exit(127);
    }

    _entrypoint_child_pid = child;

    struct sigaction action;
    memset(&action, 0, sizeof(action));
    action.sa_handler = _entrypoint_forward_signal;
    sigemptyset(&action.sa_mask);
    (void)sigaction(SIGINT, &action, NULL);
    (void)sigaction(SIGTERM, &action, NULL);
    (void)sigaction(SIGHUP, &action, NULL);
    (void)sigaction(SIGQUIT, &action, NULL);
    (void)sigprocmask(SIG_SETMASK, &original, NULL);

    while (1) {
        int status = 0;
        pid_t reaped = waitpid(-1, &status, 0);
        if (reaped < 0) {
            if (errno == EINTR) {
                continue;
            }
            if (errno == ECHILD) {
                return 0;
            }
            return 1;
        }
        if (reaped == child) {
            int exit_code = _entrypoint_exit_status(status);
            while (waitpid(-1, NULL, WNOHANG) > 0) {
            }
            return exit_code;
        }
    }
}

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
