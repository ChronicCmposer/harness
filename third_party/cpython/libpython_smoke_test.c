#include "Python.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int read_pinned_version(const char *path, char *version, size_t size) {
    FILE *file = fopen(path, "rb");
    if (file == NULL) {
        return 1;
    }
    char buffer[4096];
    size_t length = fread(buffer, 1, sizeof(buffer) - 1, file);
    int read_error = ferror(file);
    fclose(file);
    if (read_error != 0) {
        return 2;
    }
    buffer[length] = '\0';
    const char *marker = "\"version\": \"";
    char *start = strstr(buffer, marker);
    if (start == NULL) {
        return 3;
    }
    start += strlen(marker);
    char *end = strchr(start, '"');
    if (end == NULL) {
        return 4;
    }
    char *release = strchr(start, '+');
    if (release != NULL && release < end) {
        end = release;
    }
    size_t version_length = (size_t)(end - start);
    if (version_length == 0 || version_length >= size) {
        return 5;
    }
    memcpy(version, start, version_length);
    version[version_length] = '\0';
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 2) {
        return 9;
    }
    char expected_version[64];
    if (read_pinned_version(argv[1], expected_version, sizeof(expected_version)) != 0) {
        return 10;
    }
    if (setenv("CPYTHON_PINNED_VERSION", expected_version, 1) != 0) {
        return 11;
    }
    const char *srcdir = getenv("TEST_SRCDIR");
    if (srcdir == NULL) {
        return 4;
    }
    char home[4096];
    if (snprintf(home, sizeof(home), "%s/+cpython+cpython", srcdir) >= (int)sizeof(home)) {
        return 5;
    }
    if (setenv("PYTHONHOME", home, 1) != 0) {
        return 6;
    }
    if (setenv("PYTHONDONTWRITEBYTECODE", "1", 1) != 0) {
        return 7;
    }
    if (setenv("PYTHONNOUSERSITE", "1", 1) != 0) {
        return 8;
    }
    Py_InitializeEx(0);
    if (!Py_IsInitialized()) {
        return 1;
    }
    if (PyRun_SimpleString(
            "import os, sys\n"
            "expected = tuple(int(part) for part in os.environ['CPYTHON_PINNED_VERSION'].split('.'))\n"
            "assert sys.version_info[:3] == expected, sys.version_info\n"
            "value = sum(i * i for i in range(10))\n"
            "assert value == 285, value\n"
            "print(f'libpython smoke: CPython {sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}')\n") != 0) {
        Py_FinalizeEx();
        return 2;
    }
    if (Py_FinalizeEx() != 0) {
        return 3;
    }
    return 0;
}
