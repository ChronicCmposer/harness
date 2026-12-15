#ifndef GIT_BRIDGE_H
#define GIT_BRIDGE_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/*
 * Generic, policy-free bridge over the compiled Git library.
 *
 * Every operation returns 0 on success and -1 on an operational failure,
 * writing a NUL-terminated diagnostic into `error` when it is non-NULL and
 * `error_size` is non-zero. The bridge never enforces repository policy and
 * never depends on Git headers in this public interface.
 *
 * Ownership:
 *   - git_bridge_open returns an opaque handle that stays valid until
 *     git_bridge_close; close is idempotent and null-safe.
 *   - Result lists are owned by the caller and released with the matching
 *     *_free function. Every free function is null-safe and idempotent.
 */

#define GIT_BRIDGE_OID_HEX_MAX 64
#define GIT_BRIDGE_OID_HEX_SIZE (GIT_BRIDGE_OID_HEX_MAX + 1)

struct git_bridge_repo;

struct git_bridge_tag {
    char *name;
    char oid[GIT_BRIDGE_OID_HEX_SIZE];
    char peeled_oid[GIT_BRIDGE_OID_HEX_SIZE];
    int is_annotated;
};

struct git_bridge_tag_list {
    struct git_bridge_tag *items;
    size_t count;
};

struct git_bridge_status {
    int is_bare;
    int collected;
    int tracked_changes;
    int untracked_files;
};

struct git_bridge_remote {
    char *name;
    char **fetch_urls;
    size_t fetch_url_count;
};

struct git_bridge_remote_list {
    struct git_bridge_remote *items;
    size_t count;
};

struct git_bridge_remote_ref {
    char *name;
    char oid[GIT_BRIDGE_OID_HEX_SIZE];
};

struct git_bridge_remote_refs {
    struct git_bridge_remote_ref *items;
    size_t count;
};

/*
 * Discover and open a repository starting at repo_path. The caller working
 * directory and tracked Git environment variables are restored before return.
 * Only one repository may be open at a time because Git runtime state is
 * process-global.
 */
struct git_bridge_repo *git_bridge_open(const char *repo_path, char *error,
                                        size_t error_size);

/*
 * Close the repository; restores environment and releases Git repository
 * state. Passing NULL is allowed and still releases process-global Git
 * repository state, so callers can clean up after a failed open.
 */
void git_bridge_close(struct git_bridge_repo *repo);

/*
 * Read HEAD's symbolic target. On success sets *is_symbolic to 1 and writes the
 * full ref name into ref_name, or sets *is_symbolic to 0 for a detached HEAD.
 */
int git_bridge_head_symbolic(struct git_bridge_repo *repo, int *is_symbolic,
                             char *ref_name, size_t ref_name_size,
                             char *error, size_t error_size);

/* Resolve HEAD to a lowercase hexadecimal object ID. */
int git_bridge_resolve_head(struct git_bridge_repo *repo, char *out_oid,
                            size_t out_oid_size, char *error,
                            size_t error_size);

/*
 * Enumerate every refs/tags/ entry whose peeled object matches head_oid
 * (supplied as a hexadecimal object ID). Includes lightweight and annotated
 * tags and reports each tag's ref object ID, peeled ID, and tag-object flag.
 */
int git_bridge_tags_at_head(struct git_bridge_repo *repo, const char *head_oid,
                            struct git_bridge_tag_list *out, char *error,
                            size_t error_size);
void git_bridge_tags_free(struct git_bridge_tag_list *list);

/*
 * Collect generic worktree status. is_bare is set for bare repositories or
 * repositories without a worktree and collected stays 0 on an operational
 * failure during status collection.
 */
int git_bridge_worktree_status(struct git_bridge_repo *repo,
                               struct git_bridge_status *out, char *error,
                               size_t error_size);

/* Enumerate configured remotes with their names and fetch URLs. */
int git_bridge_list_remotes(struct git_bridge_repo *repo,
                            struct git_bridge_remote_list *out, char *error,
                            size_t error_size);
void git_bridge_remotes_free(struct git_bridge_remote_list *list);

/*
 * Query one configured remote through Git transport in an isolated child
 * process and return all advertised refs with their hexadecimal object IDs.
 * Transport failures do not terminate the caller; the child's diagnostic is
 * returned in error.
 */
int git_bridge_query_remote_refs(struct git_bridge_repo *repo,
                                 const char *remote_name,
                                 struct git_bridge_remote_refs *out,
                                 char *error, size_t error_size);
void git_bridge_remote_refs_free(struct git_bridge_remote_refs *refs);

#ifdef __cplusplus
}
#endif

#endif
