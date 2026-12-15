#ifndef HARNESS_TOOLS_LINT_C_COMMENT_SCANNER_H
#define HARNESS_TOOLS_LINT_C_COMMENT_SCANNER_H

#ifdef __cplusplus
extern "C" {
#endif

int find_first_comment(const char *path, unsigned *line, unsigned *column,
                       char **error_message);

#ifdef __cplusplus
}
#endif

#endif
