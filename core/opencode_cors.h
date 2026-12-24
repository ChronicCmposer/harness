#ifndef CORE_OPENCODE_CORS_H_
#define CORE_OPENCODE_CORS_H_

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define OPENCODE_CORS_MAX_ORIGINS 32
#define OPENCODE_CORS_MAX_BYTES 4096

typedef struct {
    char **argv;
    char *storage;
    int allocated;
} OpencodeCorsArgs;

static void free_opencode_cors_args(OpencodeCorsArgs *args) {
    if (args == NULL) {
        return;
    }
    if (args->allocated != 0) {
        free(args->argv);
    }
    free(args->storage);
    args->argv = NULL;
    args->storage = NULL;
    args->allocated = 0;
}

static void _opencode_cors_error(
    char *error,
    size_t error_size,
    const char *message
) {
    if (error != NULL && error_size > 0) {
        (void)snprintf(error, error_size, "%s", message);
    }
}

static char *_opencode_cors_trim(char *value) {
    while (*value == ' ' || *value == '\t') {
        value++;
    }
    size_t length = strlen(value);
    while (length > 0 && (value[length - 1] == ' ' || value[length - 1] == '\t')) {
        value[length - 1] = '\0';
        length--;
    }
    return value;
}

static int _opencode_cors_origin_valid(const char *origin) {
    const char *rest;
    if (strncmp(origin, "https://", 8) == 0) {
        rest = origin + 8;
    } else if (strncmp(origin, "http://", 7) == 0) {
        rest = origin + 7;
    } else {
        return 0;
    }
    if (*rest == '\0') {
        return 0;
    }
    for (const unsigned char *cursor = (const unsigned char *)rest; *cursor != '\0'; cursor++) {
        unsigned char value = *cursor;
        if (value <= 0x20 || value == 0x7f) {
            return 0;
        }
        if (value == '/' || value == '?' || value == '#' || value == '\\') {
            return 0;
        }
    }
    return 1;
}

static int load_opencode_cors_args(
    int argc,
    char *const argv[],
    OpencodeCorsArgs *result,
    char *error,
    size_t error_size
) {
    if (error != NULL && error_size > 0) {
        error[0] = '\0';
    }
    result->argv = (char **)argv;
    result->storage = NULL;
    result->allocated = 0;

    const char *raw = getenv("OPENCODE_CORS");
    if (raw == NULL || raw[0] == '\0') {
        return 0;
    }
    if (argc < 2 || strcmp(argv[1], "serve") != 0) {
        return 0;
    }

    size_t raw_length = strlen(raw);
    if (raw_length > OPENCODE_CORS_MAX_BYTES) {
        _opencode_cors_error(
            error,
            error_size,
            "OPENCODE_CORS is too large\n"
        );
        return 1;
    }

    char *storage = malloc(raw_length + 1);
    if (storage == NULL) {
        _opencode_cors_error(
            error,
            error_size,
            "cannot allocate OPENCODE_CORS\n"
        );
        return 1;
    }
    memcpy(storage, raw, raw_length + 1);

    char *origins[OPENCODE_CORS_MAX_ORIGINS];
    size_t count = 0;
    char *cursor = storage;
    for (;;) {
        char *comma = strchr(cursor, ',');
        if (comma != NULL) {
            *comma = '\0';
        }
        char *origin = _opencode_cors_trim(cursor);
        if (*origin == '\0') {
            free(storage);
            _opencode_cors_error(
                error,
                error_size,
                "OPENCODE_CORS contains an empty origin\n"
            );
            return 1;
        }
        if (!_opencode_cors_origin_valid(origin)) {
            free(storage);
            _opencode_cors_error(
                error,
                error_size,
                "OPENCODE_CORS contains an invalid origin\n"
            );
            return 1;
        }
        if (count >= OPENCODE_CORS_MAX_ORIGINS) {
            free(storage);
            _opencode_cors_error(
                error,
                error_size,
                "OPENCODE_CORS contains too many origins\n"
            );
            return 1;
        }
        origins[count] = origin;
        count++;
        if (comma == NULL) {
            break;
        }
        cursor = comma + 1;
    }

    size_t total = (size_t)argc + (count * 2) + 1;
    char **new_argv = calloc(total, sizeof(char *));
    if (new_argv == NULL) {
        free(storage);
        _opencode_cors_error(
            error,
            error_size,
            "cannot allocate OPENCODE_CORS arguments\n"
        );
        return 1;
    }

    for (int i = 0; i < argc; i++) {
        new_argv[i] = (char *)argv[i];
    }
    static char flag[] = "--cors";
    for (size_t i = 0; i < count; i++) {
        new_argv[(size_t)argc + (i * 2)] = flag;
        new_argv[(size_t)argc + (i * 2) + 1] = origins[i];
    }
    new_argv[(size_t)argc + (count * 2)] = NULL;

    result->argv = new_argv;
    result->storage = storage;
    result->allocated = 1;
    return 0;
}

#endif
