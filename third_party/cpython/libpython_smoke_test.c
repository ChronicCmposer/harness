#include "Python.h"
#include <stdio.h>
#include <stdlib.h>

int main(void) {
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
            "import sys\n"
            "assert sys.version_info[:3] == (3, 15, 2), sys.version_info\n"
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
