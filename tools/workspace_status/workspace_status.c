/*
 * Bazel workspace status command (--workspace_status_command).
 *
 * Emits STABLE_GIT_TAG and STABLE_GIT_COMMIT. The default (no arguments) is
 * the unstamped placeholder used by ordinary builds. `--stamped` runs the
 * strict provenance preflight (clean `main` worktree, exactly one annotated
 * tag at HEAD, every remote synced) through //third_party/git:provenance and
 * emits the validated tag and commit.
 *
 * Bazel runs this executable through a shell with the workspace root as its
 * working directory. The library never prints; this CLI owns stderr
 * diagnostics and returns a nonzero exit status on any failure.
 */
#ifndef _POSIX_C_SOURCE
#define _POSIX_C_SOURCE 200809L
#endif

#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "provenance.h"

#define UNSTAMPED_TAG "v0.0.0"
/* Exactly 40 zeros: the SHA-1 "no commit" placeholder. */
#define UNSTAMPED_COMMIT "0000000000000000000000000000000000000000"
#define TAG_BUFFER_SIZE 1024
#define COMMIT_BUFFER_SIZE 64
#define ERROR_BUFFER_SIZE 4096

static int emit_unstamped(void) {
    printf("STABLE_GIT_TAG %s\n", UNSTAMPED_TAG);
    printf("STABLE_GIT_COMMIT %s\n", UNSTAMPED_COMMIT);
    return 0;
}

static int print_usage(const char *program) {
    fprintf(stderr, "workspace_status: usage: %s [--stamped]\n", program);
    return 2;
}

static int emit_stamped(void) {
    char error[ERROR_BUFFER_SIZE];
    char cwd[PATH_MAX];
    char tag[TAG_BUFFER_SIZE];
    char commit[COMMIT_BUFFER_SIZE];

    if (getcwd(cwd, sizeof(cwd)) == NULL) {
        fprintf(stderr, "workspace_status: cannot determine working directory\n");
        return 1;
    }

    error[0] = '\0';
    if (harness_git_init(cwd, error, sizeof(error)) != 0) {
        fprintf(stderr, "workspace_status: %s\n", error);
        harness_git_deinit();
        return 1;
    }

    error[0] = '\0';
    if (harness_git_preflight(error, sizeof(error)) != 0) {
        fprintf(stderr, "workspace_status: %s\n", error);
        harness_git_deinit();
        return 1;
    }

    if (harness_git_stable_tag(tag, sizeof(tag)) != 0) {
        fprintf(stderr, "workspace_status: failed to read validated tag\n");
        harness_git_deinit();
        return 1;
    }
    if (harness_git_stable_commit(commit, sizeof(commit)) != 0) {
        fprintf(stderr, "workspace_status: failed to read validated commit\n");
        harness_git_deinit();
        return 1;
    }

    printf("STABLE_GIT_TAG %s\n", tag);
    printf("STABLE_GIT_COMMIT %s\n", commit);
    harness_git_deinit();
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 1) {
        return emit_unstamped();
    }
    if (argc == 2 && strcmp(argv[1], "--stamped") == 0) {
        return emit_stamped();
    }
    return print_usage(argv[0]);
}
