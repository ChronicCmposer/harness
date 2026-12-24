#include "entrypoint_common.h"
#include "opencode_cors.h"
#include "opencode_password.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

extern char **environ;


#define MC_MODEL_POOLING_DIR \
    "/data/models/.pooling-metadata/" \
    "6f1b7d474d1fe77ecfbaccaf01cd42866377ac26806b644145f80275276e1bdb"


#define MC_BUNDLED_MODEL \
    "/config/opencode/plugins/magic-context/" \
    "models/Xenova/all-MiniLM-L6-v2"
#define MC_DATA_MODEL_LINK "/data/models/Xenova/all-MiniLM-L6-v2"
static void ensure_dir(const char *path, mode_t mode) {
    if (mkdir(path, mode) != 0 && errno != EEXIST) {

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


static void export_cpu_limit(void) {
    int limit = cgroup_cpu_limit();
    if (limit <= 0) {
        return;
    }
    char value[16];
    (void)snprintf(value, sizeof(value), "%d", limit);
    (void)setenv("MAGIC_CONTEXT_INTRA_OP_THREADS", value, 0);
}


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
    static const char password_failure_prefix[] = "opencode_entrypoint: ";
    static const char newline[] = "\n";

    (void)envp;

    char password_error[256];
    if (load_opencode_password(password_error, sizeof(password_error)) != 0) {
        (void)write(2, password_failure_prefix, sizeof(password_failure_prefix) - 1);
        (void)write(2, password_error, strlen(password_error));
        (void)write(2, newline, sizeof(newline) - 1);
        return 1;
    }

    OpencodeCorsArgs cors_args;
    char cors_error[256];
    if (load_opencode_cors_args(argc, argv, &cors_args, cors_error, sizeof(cors_error)) != 0) {
        (void)write(2, password_failure_prefix, sizeof(password_failure_prefix) - 1);
        (void)write(2, cors_error, strlen(cors_error));
        (void)write(2, newline, sizeof(newline) - 1);
        return 1;
    }

    write_nativelink_bazelrc();
    seed_magic_context_storage();
    export_cpu_limit();

    int status = run_entrypoint_supervisor(
        "/bin/opencode",
        cors_args.argv,
        environ,
        failure
    );
    free_opencode_cors_args(&cors_args);
    return status;
}
