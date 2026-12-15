/*
 * PID 1 replacement for the opencode image.
 *
 * The contract fixes the exec path: this process must become /bin/opencode and
 * hand it the container's argv and environment unchanged. Before that, write
 * the optional NativeLink rc fragment derived from the container environment,
 * seed the magic-context model-cache metadata under /data, and export the CPU
 * limit. If execve fails there is
 * nothing left to run, so report one line on stderr and exit 127 rather than
 * returning a misleading success.
 */
#include "entrypoint_common.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

extern char **environ;

/* sha256("Xenova/all-MiniLM-L6-v2"), the plugin's pooling-metadata key. */
#define MC_MODEL_POOLING_DIR \
    "/data/models/.pooling-metadata/" \
    "6f1b7d474d1fe77ecfbaccaf01cd42866377ac26806b644145f80275276e1bdb"

/* Where the plugin bundle stores the bundled q8 weights. localModelPath in the
 * transformers runtime already resolves here, but seeding a /data symlink lets
 * consumers that look under the storage dir find the model too. */
#define MC_BUNDLED_MODEL \
    "/config/opencode/plugins/magic-context/" \
    "models/Xenova/all-MiniLM-L6-v2"
#define MC_DATA_MODEL_LINK "/data/models/Xenova/all-MiniLM-L6-v2"

static void ensure_dir(const char *path, mode_t mode) {
    if (mkdir(path, mode) != 0 && errno != EEXIST) {
        /* Seeding is best effort: a missing/read-only /data must not stop
         * OpenCode from starting. */
    }
}

static long read_long_file(const char *path) {
    char buf[64];
    FILE *file = fopen(path, "r");
    if (file == NULL) {
        return -1;
    }
    if (fgets(buf, sizeof(buf), file) == NULL) {
        (void)fclose(file);
        return -1;
    }
    (void)fclose(file);
    return strtol(buf, NULL, 10);
}

/*
 * Returns the container's CPU limit in whole cores, or 0 when no quota is set
 * (or it cannot be read). onnxruntime-node otherwise sizes its intra-op thread
 * pool from every visible CPU, which oversubscribes a quota-limited container.
 * Supports cgroup v2 (`cpu.max`) and the v1 CFS quota/period pair.
 */
static int cgroup_cpu_limit(void) {
    FILE *file = fopen("/sys/fs/cgroup/cpu.max", "r");
    if (file != NULL) {
        char quota[64];
        char period[64];
        int fields = fscanf(file, "%63s %63s", quota, period);
        (void)fclose(file);
        if (fields == 2 && strcmp(quota, "max") != 0) {
            long q = strtol(quota, NULL, 10);
            long p = strtol(period, NULL, 10);
            if (q > 0 && p > 0) {
                return (int)((q + p - 1) / p);
            }
        }
    }

    long q = read_long_file("/sys/fs/cgroup/cpu/cpu.cfs_quota_us");
    long p = read_long_file("/sys/fs/cgroup/cpu/cpu.cfs_period_us");
    if (q > 0 && p > 0) {
        return (int)((q + p - 1) / p);
    }
    return 0;
}

/*
 * Export the cgroup-derived CPU cap for the plugin's ORT session patch (P3).
 * An operator-supplied value wins; we only fill in a default.
 */
static void export_cpu_limit(void) {
    int limit = cgroup_cpu_limit();
    if (limit <= 0) {
        return;
    }
    char value[16];
    (void)snprintf(value, sizeof(value), "%d", limit);
    (void)setenv("MAGIC_CONTEXT_INTRA_OP_THREADS", value, 0);
}

/*
 * The plugin stores its model cache under $MAGIC_CONTEXT_STORAGE_DIR/models.
 * Its first-use preflight otherwise fetches modules.json/config.json from
 * Hugging Face at the mutable `main` revision. Writing the resolution record
 * up front keeps a fully bundled model load offline; the model weights
 * themselves live under the plugin directory, not this cache.
 */
static void seed_magic_context_storage(void) {
    static const char resolution[] =
        "{\"status\":\"ready\",\"pooling\":\"mean\",\"normalize\":true,"
        "\"declared\":false,\"reason\":\"bundled Xenova/all-MiniLM-L6-v2; "
        "mean pooling and normalization\"}\n";
    static const char path[] = MC_MODEL_POOLING_DIR "/resolution.json";

    ensure_dir("/data", 0755);
    ensure_dir("/data/models", 0755);
    ensure_dir("/data/models/.pooling-metadata", 0755);
    ensure_dir(MC_MODEL_POOLING_DIR, 0700);

    /* Point the storage-dir model path at the read-only bundled weights.
     * lstat() (not access()) decides what is already there: access() follows a
     * dangling symlink and reports ENOENT, which would make symlink() fail with
     * EEXIST and leave the link dangling. Create the link on a fresh volume,
     * repair a dangling one, and leave a real file/directory or a symlink that
     * already resolves untouched. */
    ensure_dir("/data/models/Xenova", 0755);
    struct stat existing;
    if (lstat(MC_DATA_MODEL_LINK, &existing) != 0) {
        (void)symlink(MC_BUNDLED_MODEL, MC_DATA_MODEL_LINK);
    } else if (S_ISLNK(existing.st_mode)) {
        struct stat target;
        if (stat(MC_DATA_MODEL_LINK, &target) != 0) {
            (void)unlink(MC_DATA_MODEL_LINK);
            (void)symlink(MC_BUNDLED_MODEL, MC_DATA_MODEL_LINK);
        }
    }

    if (access(path, F_OK) == 0) {
        return;
    }

    int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0) {
        return;
    }
    (void)write(fd, resolution, sizeof(resolution) - 1);
    (void)close(fd);
}

int main(int argc, char **argv, char **envp) {
    static const char failure[] =
        "opencode_entrypoint: execve /bin/opencode failed\n";

    (void)argc;
    (void)envp;
    write_nativelink_bazelrc();
    seed_magic_context_storage();
    export_cpu_limit();
    /* setenv() updated environ; pass it so the new variable reaches the app. */
    execve("/bin/opencode", argv, environ);

    (void)write(2, failure, sizeof(failure) - 1);
    _exit(127);
}
