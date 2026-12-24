#define _POSIX_C_SOURCE 200809L

#include "opencode_cors.h"

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int failures = 0;

static void check(int condition, const char *label, const char *detail) {
    if (!condition) {
        fprintf(stderr, "FAIL: %s: %s\n", label, detail);
        failures++;
    }
}

static void reset_env(void) {
    (void)unsetenv("OPENCODE_CORS");
}

static int argv_equal(char *const left[], char *const right[], int count) {
    for (int i = 0; i < count; i++) {
        if (left[i] == NULL || right[i] == NULL) {
            return left[i] == right[i];
        }
        if (strcmp(left[i], right[i]) != 0) {
            return 0;
        }
    }
    return left[count] == NULL && right[count] == NULL;
}

static void test_unset_empty_and_non_serve(void) {
    char *argv[] = {"opencode", "serve", "--hostname", "127.0.0.1", "--port", "4096", NULL};
    OpencodeCorsArgs result;

    reset_env();
    char error[256];
    memset(error, 'x', sizeof(error));
    check(load_opencode_cors_args(6, argv, &result, error, sizeof(error)) == 0, "unset", "loader must succeed");
    check(result.argv == argv && result.allocated == 0, "unset", "argv must be unchanged");
    check(error[0] == '\0', "unset", "error must be cleared");
    free_opencode_cors_args(&result);

    reset_env();
    (void)setenv("OPENCODE_CORS", "", 1);
    check(load_opencode_cors_args(6, argv, &result, error, sizeof(error)) == 0, "empty", "loader must succeed");
    check(result.argv == argv && result.allocated == 0, "empty", "argv must be unchanged");
    free_opencode_cors_args(&result);

    reset_env();
    (void)setenv("OPENCODE_CORS", "https://code.cmposer.cc", 1);
    char *other[] = {"opencode", "--version", NULL};
    check(load_opencode_cors_args(2, other, &result, error, sizeof(error)) == 0, "non-serve", "loader must succeed");
    check(result.argv == other && result.allocated == 0, "non-serve", "argv must be unchanged");
    free_opencode_cors_args(&result);
    reset_env();
}

static void test_single_and_multiple_origins(void) {
    char *argv[] = {"opencode", "serve", "--hostname", "127.0.0.1", "--port", "4096", NULL};
    OpencodeCorsArgs result;
    char error[256];

    reset_env();
    (void)setenv("OPENCODE_CORS", "https://code.cmposer.cc", 1);
    check(load_opencode_cors_args(6, argv, &result, error, sizeof(error)) == 0, "single", "loader must succeed");
    char *single_expected[] = {
        "opencode", "serve", "--hostname", "127.0.0.1", "--port", "4096",
        "--cors", "https://code.cmposer.cc", NULL
    };
    check(argv_equal(result.argv, single_expected, 8), "single", "argv must append one --cors origin pair");
    check(strcmp(getenv("OPENCODE_CORS"), "https://code.cmposer.cc") == 0, "single", "environment must not be mutated");
    free_opencode_cors_args(&result);

    reset_env();
    (void)setenv("OPENCODE_CORS", "https://code.cmposer.cc, http://localhost:3000", 1);
    check(load_opencode_cors_args(6, argv, &result, error, sizeof(error)) == 0, "multiple", "loader must succeed");
    char *multiple_expected[] = {
        "opencode", "serve", "--hostname", "127.0.0.1", "--port", "4096",
        "--cors", "https://code.cmposer.cc", "--cors", "http://localhost:3000", NULL
    };
    check(argv_equal(result.argv, multiple_expected, 10), "multiple", "argv must append one pair per trimmed origin");
    free_opencode_cors_args(&result);
    reset_env();
}

static void expect_failure(const char *label, const char *value) {
    char *argv[] = {"opencode", "serve", NULL};
    OpencodeCorsArgs result;
    char error[256];
    reset_env();
    if (value != NULL) {
        (void)setenv("OPENCODE_CORS", value, 1);
    }
    int status = load_opencode_cors_args(2, argv, &result, error, sizeof(error));
    check(status != 0, label, "loader must fail");
    check(result.argv == argv && result.allocated == 0, label, "argv must remain unchanged on failure");
    check(error[0] != '\0', label, "failure must report a diagnostic");
    if (value != NULL && value[0] != '\0') {
        check(strstr(error, value) == NULL, label, "diagnostic must not contain the environment value");
    }
    free_opencode_cors_args(&result);
    reset_env();
}

static void test_invalid_origins(void) {
    expect_failure("whitespace-only", "   ");
    expect_failure("missing scheme", "code.cmposer.cc");
    expect_failure("trailing slash", "https://code.cmposer.cc/");
    expect_failure("path", "https://code.cmposer.cc/api");
    expect_failure("query", "https://code.cmposer.cc?x=1");
    expect_failure("fragment", "https://code.cmposer.cc#x");
    expect_failure("embedded space", "https://code.cmposer.cc x");
    expect_failure("newline", "https://code.cmposer.cc\n");
    expect_failure("empty segment", "https://code.cmposer.cc,");
    expect_failure("double comma", "https://a.example,,https://b.example");
    expect_failure("scheme only", "https://");

    char oversized[OPENCODE_CORS_MAX_BYTES + 2];
    memset(oversized, 'a', OPENCODE_CORS_MAX_BYTES + 1);
    oversized[OPENCODE_CORS_MAX_BYTES + 1] = '\0';
    expect_failure("oversized", oversized);

    char many[2048];
    size_t used = 0;
    for (size_t i = 0; i < OPENCODE_CORS_MAX_ORIGINS + 1; i++) {
        if (i > 0) {
            many[used++] = ',';
        }
        const char *origin = "https://a.example";
        size_t length = strlen(origin);
        memcpy(many + used, origin, length);
        used += length;
    }
    many[used] = '\0';
    expect_failure("too many", many);
}

int main(void) {
    test_unset_empty_and_non_serve();
    test_single_and_multiple_origins();
    test_invalid_origins();
    if (failures != 0) {
        fprintf(stderr, "%d check(s) failed\n", failures);
        return 1;
    }
    printf("opencode_cors_test: all checks passed\n");
    return 0;
}
