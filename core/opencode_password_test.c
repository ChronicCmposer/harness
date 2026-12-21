#define _POSIX_C_SOURCE 200809L

#include "opencode_password.h"

#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int failures = 0;
static char test_root[1024];

static void check(int condition, const char *label, const char *detail) {
    if (!condition) {
        fprintf(stderr, "FAIL: %s: %s\n", label, detail);
        failures++;
    }
}

static void reset_env(void) {
    (void)unsetenv("OPENCODE_PASSWORD_FILE");
    (void)unsetenv("OPENCODE_PASSWORD");
}

static int write_bytes(const char *path, const void *data, size_t size) {
    int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0600);
    if (fd < 0) {
        return -1;
    }
    const unsigned char *bytes = data;
    size_t written = 0;
    while (written < size) {
        ssize_t count = write(fd, bytes + written, size - written);
        if (count < 0) {
            if (errno == EINTR) {
                continue;
            }
            (void)close(fd);
            return -1;
        }
        written += (size_t)count;
    }
    return close(fd) == 0 ? 0 : -1;
}

static void make_path(char *path, size_t path_size, const char *name) {
    int length = snprintf(path, path_size, "%s/%s", test_root, name);
    check(
        length > 0 && (size_t)length < path_size,
        name,
        "test path fits in buffer"
    );
    if (length <= 0 || (size_t)length >= path_size) {
        path[0] = '\0';
    }
}

static void require_file(
    const char *label,
    const char *path,
    const void *data,
    size_t size
) {
    check(write_bytes(path, data, size) == 0, label, "write test file");
}

static void expect_failure(
    const char *label,
    const char *path,
    const char *secret
) {
    reset_env();
    (void)setenv("OPENCODE_PASSWORD_FILE", path, 1);
    char error[256] = {0};
    int result = load_opencode_password(error, sizeof(error));
    check(result != 0, label, "loader must fail");
    check(error[0] != '\0', label, "failure must report a diagnostic");
    check(
        getenv("OPENCODE_PASSWORD") == NULL,
        label,
        "failure must not set OPENCODE_PASSWORD"
    );
    if (secret != NULL) {
        check(
            strstr(error, secret) == NULL,
            label,
            "diagnostic must not contain the password"
        );
    }
    reset_env();
}

static void expect_success(
    const char *label,
    const char *path,
    const char *expected
) {
    reset_env();
    (void)setenv("OPENCODE_PASSWORD_FILE", path, 1);
    char error[256];
    memset(error, 'x', sizeof(error));
    int result = load_opencode_password(error, sizeof(error));
    check(result == 0, label, "loader must succeed");
    check(error[0] == '\0', label, "success must clear the diagnostic");
    const char *value = getenv("OPENCODE_PASSWORD");
    check(
        value != NULL && strcmp(value, expected) == 0,
        label,
        "OPENCODE_PASSWORD must match the trimmed file content"
    );
    reset_env();
}

static void test_unset_and_empty_variable(void) {
    reset_env();
    char error[256] = {0};
    int result = load_opencode_password(error, sizeof(error));
    check(result == 0, "unset file", "loader must succeed");
    check(
        getenv("OPENCODE_PASSWORD") == NULL,
        "unset file",
        "OPENCODE_PASSWORD must remain unset"
    );

    (void)setenv("OPENCODE_PASSWORD", "preserved-password", 1);
    (void)unsetenv("OPENCODE_PASSWORD_FILE");
    result = load_opencode_password(error, sizeof(error));
    check(result == 0, "unset file with existing password", "loader must succeed");
    const char *value = getenv("OPENCODE_PASSWORD");
    check(
        value != NULL && strcmp(value, "preserved-password") == 0,
        "unset file with existing password",
        "existing OPENCODE_PASSWORD must be preserved"
    );

    reset_env();
    (void)setenv("OPENCODE_PASSWORD_FILE", "", 1);
    result = load_opencode_password(error, sizeof(error));
    check(result == 0, "empty file variable", "loader must succeed");
    check(
        getenv("OPENCODE_PASSWORD") == NULL,
        "empty file variable",
        "OPENCODE_PASSWORD must remain unset"
    );
    reset_env();
}

static void test_valid_files(void) {
    char path[1536];
    static const char secret[] = "secret-value-1";
    static const char with_newline[] = "secret-value-1\n";

    make_path(path, sizeof(path), "valid-newline");
    require_file("valid file with newline", path, with_newline, sizeof(with_newline) - 1);
    expect_success("valid file with newline", path, secret);

    static const char without_newline[] = "secret-value-2";
    make_path(path, sizeof(path), "valid-no-newline");
    require_file(
        "valid file without newline",
        path,
        without_newline,
        sizeof(without_newline) - 1
    );
    expect_success("valid file without newline", path, without_newline);
}

static void test_environment_conflict(void) {
    char path[1536];
    static const char secret[] = "conflict-file-secret";
    static const char content[] = "conflict-file-secret\n";
    static const char existing[] = "conflict-env-secret";

    make_path(path, sizeof(path), "conflict");
    require_file("existing password conflict", path, content, sizeof(content) - 1);
    reset_env();
    (void)setenv("OPENCODE_PASSWORD_FILE", path, 1);
    (void)setenv("OPENCODE_PASSWORD", existing, 1);
    char error[256] = {0};
    int result = load_opencode_password(error, sizeof(error));
    check(result != 0, "existing password conflict", "loader must fail");
    check(
        error[0] != '\0',
        "existing password conflict",
        "failure must report a diagnostic"
    );
    const char *value = getenv("OPENCODE_PASSWORD");
    check(
        value != NULL && strcmp(value, existing) == 0,
        "existing password conflict",
        "existing OPENCODE_PASSWORD must be preserved"
    );
    check(
        strstr(error, secret) == NULL,
        "existing password conflict",
        "diagnostic must not contain the file password"
    );
    check(
        strstr(error, existing) == NULL,
        "existing password conflict",
        "diagnostic must not contain the existing password"
    );
    reset_env();
}

static void test_missing_and_unreadable_paths(void) {
    char path[1536];
    make_path(path, sizeof(path), "missing-file");
    expect_failure("missing file", path, NULL);

    char blocker[1536];
    make_path(blocker, sizeof(blocker), "blocker");
    require_file("unreadable path", blocker, "x", 1);
    make_path(path, sizeof(path), "blocker/child");
    expect_failure("unreadable path", path, NULL);

    make_path(path, sizeof(path), "directory");
    check(mkdir(path, 0700) == 0, "non-regular file", "create directory");
    expect_failure("non-regular file", path, NULL);

    if (geteuid() != 0) {
        char restricted[1536];
        static const char secret[] = "unreadable-secret";
        make_path(restricted, sizeof(restricted), "unreadable");
        require_file(
            "unreadable permission file",
            restricted,
            "unreadable-secret\n",
            sizeof("unreadable-secret\n") - 1
        );
        check(
            chmod(restricted, 0000) == 0,
            "unreadable permission file",
            "chmod test file"
        );
        expect_failure("unreadable permission file", restricted, secret);
        (void)chmod(restricted, 0600);
    }
}

static void test_malformed_content(void) {
    char path[1536];

    static const char empty[] = "";
    make_path(path, sizeof(path), "empty");
    require_file("empty file", path, empty, 0);
    expect_failure("empty file", path, NULL);

    static const char newline_only[] = "\n";
    make_path(path, sizeof(path), "newline-only");
    require_file("newline-only file", path, newline_only, sizeof(newline_only) - 1);
    expect_failure("newline-only file", path, NULL);

    static const char double_newline[] = "SECRET-DOUBLE\n\n";
    make_path(path, sizeof(path), "double-newline");
    require_file(
        "double trailing newline",
        path,
        double_newline,
        sizeof(double_newline) - 1
    );
    expect_failure("double trailing newline", path, "SECRET-DOUBLE");

    static const char embedded_newline[] = "SECRET-EMBED\nmore";
    make_path(path, sizeof(path), "embedded-newline");
    require_file(
        "embedded newline",
        path,
        embedded_newline,
        sizeof(embedded_newline) - 1
    );
    expect_failure("embedded newline", path, "SECRET-EMBED");

    static const char carriage_return[] = "SECRET-CR\rreturn";
    make_path(path, sizeof(path), "carriage-return");
    require_file(
        "carriage return",
        path,
        carriage_return,
        sizeof(carriage_return) - 1
    );
    expect_failure("carriage return", path, "SECRET-CR");

    static const char crlf[] = "SECRET-CRLF\r\n";
    make_path(path, sizeof(path), "crlf");
    require_file("crlf", path, crlf, sizeof(crlf) - 1);
    expect_failure("crlf", path, "SECRET-CRLF");

    static const char nul_content[] = {
        'S', 'E', 'C', 'R', 'E', 'T', '-', 'N', 'U', 'L', '\0', 'x'
    };
    make_path(path, sizeof(path), "nul");
    require_file("embedded nul", path, nul_content, sizeof(nul_content));
    expect_failure("embedded nul", path, "SECRET-NUL");
}

static void test_size_bound(void) {
    char path[1536];
    static const char marker[] = "SECRET-OVERSIZED";

    char *oversized = malloc(OPENCODE_PASSWORD_MAX_BYTES + 1);
    check(oversized != NULL, "oversized file", "allocate oversized content");
    if (oversized != NULL) {
        memset(oversized, 'a', OPENCODE_PASSWORD_MAX_BYTES + 1);
        memcpy(oversized, marker, sizeof(marker) - 1);
        make_path(path, sizeof(path), "oversized");
        require_file(
            "oversized file",
            path,
            oversized,
            OPENCODE_PASSWORD_MAX_BYTES + 1
        );
        expect_failure("oversized file", path, marker);
        free(oversized);
    }

    char *max_password = malloc(OPENCODE_PASSWORD_MAX_BYTES + 1);
    check(max_password != NULL, "maximum-sized file", "allocate maximum content");
    if (max_password != NULL) {
        static const char prefix[] = "SECRET-MAX";
        memset(max_password, 'b', OPENCODE_PASSWORD_MAX_BYTES);
        memcpy(max_password, prefix, sizeof(prefix) - 1);
        max_password[OPENCODE_PASSWORD_MAX_BYTES] = '\0';
        make_path(path, sizeof(path), "maximum-size");
        require_file(
            "maximum-sized file",
            path,
            max_password,
            OPENCODE_PASSWORD_MAX_BYTES
        );
        expect_success("maximum-sized file", path, max_password);
        free(max_password);
    }
}

int main(void) {
    const char *tmp = getenv("TEST_TMPDIR");
    if (tmp == NULL || tmp[0] == '\0') {
        tmp = "/tmp";
    }
    int length = snprintf(
        test_root,
        sizeof(test_root),
        "%s/opencode_password_test_XXXXXX",
        tmp
    );
    if (length <= 0 || (size_t)length >= sizeof(test_root) || mkdtemp(test_root) == NULL) {
        fprintf(stderr, "FAIL: cannot create test temporary directory\n");
        return 1;
    }

    test_unset_and_empty_variable();
    test_valid_files();
    test_environment_conflict();
    test_missing_and_unreadable_paths();
    test_malformed_content();
    test_size_bound();

    if (failures != 0) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("opencode_password_test: all checks passed\n");
    return 0;
}
