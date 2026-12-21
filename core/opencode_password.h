#ifndef CORE_OPENCODE_PASSWORD_H_
#define CORE_OPENCODE_PASSWORD_H_

#include <errno.h>
#include <fcntl.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#define OPENCODE_PASSWORD_MAX_BYTES 4096

static void _opencode_password_error(
    char *error,
    size_t error_size,
    const char *message
) {
    if (error != NULL && error_size > 0) {
        (void)snprintf(error, error_size, "%s", message);
    }
}

static int load_opencode_password(char *error, size_t error_size) {
    if (error != NULL && error_size > 0) {
        error[0] = '\0';
    }

    const char *path = getenv("OPENCODE_PASSWORD_FILE");
    if (path == NULL || path[0] == '\0') {
        return 0;
    }

    const char *existing = getenv("OPENCODE_PASSWORD");
    if (existing != NULL && existing[0] != '\0') {
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is set while OPENCODE_PASSWORD is already set\n"
        );
        return 1;
    }

    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    if (fd < 0) {
        _opencode_password_error(
            error,
            error_size,
            "cannot open OPENCODE_PASSWORD_FILE\n"
        );
        return 1;
    }

    struct stat info;
    if (fstat(fd, &info) != 0) {
        (void)close(fd);
        _opencode_password_error(
            error,
            error_size,
            "cannot stat OPENCODE_PASSWORD_FILE\n"
        );
        return 1;
    }
    if (!S_ISREG(info.st_mode)) {
        (void)close(fd);
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is not a regular file\n"
        );
        return 1;
    }
    if (info.st_size <= 0) {
        (void)close(fd);
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is empty\n"
        );
        return 1;
    }
    if (info.st_size > (off_t)OPENCODE_PASSWORD_MAX_BYTES) {
        (void)close(fd);
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is too large\n"
        );
        return 1;
    }

    char buffer[OPENCODE_PASSWORD_MAX_BYTES + 2];
    size_t total = 0;
    for (;;) {
        if (total == sizeof(buffer)) {
            break;
        }
        ssize_t count = read(fd, buffer + total, sizeof(buffer) - total);
        if (count < 0) {
            if (errno == EINTR) {
                continue;
            }
            (void)close(fd);
            memset(buffer, 0, sizeof(buffer));
            _opencode_password_error(
                error,
                error_size,
                "cannot read OPENCODE_PASSWORD_FILE\n"
            );
            return 1;
        }
        if (count == 0) {
            break;
        }
        total += (size_t)count;
    }
    (void)close(fd);

    if (total == 0) {
        memset(buffer, 0, sizeof(buffer));
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is empty\n"
        );
        return 1;
    }
    if (total > OPENCODE_PASSWORD_MAX_BYTES) {
        memset(buffer, 0, sizeof(buffer));
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is too large\n"
        );
        return 1;
    }

    size_t length = total;
    if (buffer[length - 1] == '\n') {
        length--;
    }
    if (length == 0) {
        memset(buffer, 0, sizeof(buffer));
        _opencode_password_error(
            error,
            error_size,
            "OPENCODE_PASSWORD_FILE is empty\n"
        );
        return 1;
    }

    for (size_t i = 0; i < length; i++) {
        unsigned char value = (unsigned char)buffer[i];
        if (value == '\0' || value == '\n' || value == '\r') {
            memset(buffer, 0, sizeof(buffer));
            _opencode_password_error(
                error,
                error_size,
                "OPENCODE_PASSWORD_FILE contains invalid characters\n"
            );
            return 1;
        }
    }

    buffer[length] = '\0';
    int result = 0;
    if (setenv("OPENCODE_PASSWORD", buffer, 1) != 0) {
        _opencode_password_error(
            error,
            error_size,
            "cannot set OPENCODE_PASSWORD\n"
        );
        result = 1;
    }
    memset(buffer, 0, sizeof(buffer));
    return result;
}

#endif
