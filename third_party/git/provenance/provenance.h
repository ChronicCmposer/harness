#ifndef GIT_PROVENANCE_H
#define GIT_PROVENANCE_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Return codes:
 *   0  success
 *  -1  error: bad arguments, output buffer too small, repository
 *      discovery/initialization failure, uninitialized adapter, or a failed
 *      preflight check
 *
 * Functions that take an error buffer write a descriptive, NUL-terminated
 * message into it on failure. The library never writes to stderr. Caller
 * buffers are always NUL-terminated when they are non-NULL and have
 * non-zero size; getters have no error-buffer parameter and leave `out`
 * empty on error when it is safe to do so.
 *
 * harness_git_init(repo_path, error, error_size):
 *   Discovers a repository starting from repo_path using Git-style
 *   discovery. repo_path may be absolute or relative and may point to any
 *   directory inside a worktree, a bare repository, or a linked worktree.
 *   Submodules are not handled specially. The process working directory
 *   is restored before returning, including on failure. Git globals
 *   (`the_repository`, runtime initialization) are initialized once per
 *   process and preserved across deinit/re-init cycles.
 *
 *   Repeated calls while initialized fail with -1. Call
 *   harness_git_deinit() before initializing a (possibly different)
 *   repository again.
 *
 * harness_git_preflight(error, error_size):
 *   Validates strict provenance state for the initialized repository, both
 *   locally and against every configured remote.
 *
 *   Local checks: the checked-out branch is `main` (not detached), the
 *   worktree is clean including untracked non-ignored files (vacuous for a
 *   bare repository), and exactly one tag points at HEAD and that tag is
 *   annotated.
 *
 *   Remote checks: at least one remote must be configured; each remote must
 *   have exactly one fetch URL; and each remote must advertise
 *   `refs/heads/main` at the local HEAD commit, `refs/tags/<tag>` at the
 *   local annotated tag object, and the peeled `refs/tags/<tag>^{}` at the
 *   local HEAD commit. Remote refs are queried through Git's normal
 *   transport machinery over the configured URL, so SSH URLs resolve the
 *   SSH command from `GIT_SSH_COMMAND`, `core.sshCommand`, `GIT_SSH`, or
 *   `ssh`.
 *
 *   Every local and per-remote failure is reported together,
 *   newline-separated, in `error`. Remote transport failures are isolated
 *   in a child process so a Git `die()` during a remote query cannot
 *   terminate the adapter; the failure is reported per remote and the
 *   remaining remotes and checks still run. When a local check fails such
 *   that an expected value is unavailable, the corresponding remote ref
 *   comparison is skipped while URL and transport checks still run.
 *
 *   Returns 0 only when every local and remote check passes, caching the
 *   validated HEAD object ID and tag name for the getters; otherwise
 *   returns -1 and invalidates the cache.
 *
 * harness_git_stable_commit(out, out_size):
 *   Writes the validated lowercase hexadecimal HEAD object ID. Requires a
 *   successful init followed by a successful preflight on a still-active
 *   adapter. Returns -1 otherwise (or if the output buffer is too small),
 *   leaving `out` empty.
 *
 * harness_git_stable_tag(out, out_size):
 *   Writes the validated tag name (without "refs/tags/") of the single
 *   annotated tag pointing at HEAD. Requires a successful init followed by
 *   a successful preflight on a still-active adapter. Returns -1 otherwise
 *   (or if the output buffer is too small), leaving `out` empty.
 *
 * harness_git_deinit():
 *   Idempotent cleanup of repository state and adapter-owned memory.
 *   The process-global Git runtime itself is not torn down; a subsequent
 *   harness_git_init() reinitializes repository state cleanly.
 */

int harness_git_init(const char *repo_path, char *error, size_t error_size);
int harness_git_preflight(char *error, size_t error_size);
int harness_git_stable_commit(char *out, size_t out_size);
int harness_git_stable_tag(char *out, size_t out_size);
void harness_git_deinit(void);

#ifdef __cplusplus
}
#endif

#endif
