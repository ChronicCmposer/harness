#include "comment_scanner.h"

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *USAGE =
    "usage: no_comments <c-file>\n"
    "       no_comments [--name <display>] <c-file>\n"
    "       no_comments --log <path> --exit-code <path> [--name <display>] <c-file>\n";

struct options {
  const char *display;
  const char *file;
  const char *log_path;
  const char *exit_path;
};

struct comment_location {
  unsigned line;
  unsigned column;
};

static int parse_args(int argc, char **argv, struct options *opts) {
  memset(opts, 0, sizeof(*opts));
  int positional_count = 0;
  for (int i = 1; i < argc; i++) {
    if (strcmp(argv[i], "--log") == 0) {
      if (i + 1 >= argc || argv[i + 1][0] == '\0') {
        return 0;
      }
      opts->log_path = argv[++i];
    } else if (strcmp(argv[i], "--exit-code") == 0) {
      if (i + 1 >= argc || argv[i + 1][0] == '\0') {
        return 0;
      }
      opts->exit_path = argv[++i];
    } else if (strcmp(argv[i], "--name") == 0) {
      if (i + 1 >= argc) {
        return 0;
      }
      opts->display = argv[++i];
    } else {
      if (argv[i][0] == '-') {
        return 0;
      }
      positional_count++;
      if (positional_count != 1) {
        return 0;
      }
      opts->file = argv[i];
    }
  }
  if (positional_count != 1) {
    return 0;
  }
  if ((opts->log_path == NULL) != (opts->exit_path == NULL)) {
    return 0;
  }
  if (opts->display == NULL) {
    opts->display = opts->file;
  }
  return 1;
}

static int file_is_readable(const char *path) {
  FILE *file = fopen(path, "rb");
  if (file == NULL) {
    return 0;
  }
  fclose(file);
  return 1;
}

static int write_verdict(const char *log_path, const char *exit_path, int code,
                         const char *message) {
  FILE *log = fopen(log_path, "wb");
  if (log == NULL) {
    return 0;
  }
  if (message != NULL && fputs(message, log) == EOF) {
    fclose(log);
    return 0;
  }
  if (fclose(log) != 0) {
    return 0;
  }

  FILE *exit_file = fopen(exit_path, "wb");
  if (exit_file == NULL) {
    return 0;
  }
  if (fprintf(exit_file, "%d\n", code) < 0) {
    fclose(exit_file);
    return 0;
  }
  if (fclose(exit_file) != 0) {
    return 0;
  }
  return 1;
}

int run(int argc, char **argv, FILE *out, FILE *err) {
  struct options opts;
  if (!parse_args(argc, argv, &opts)) {
    fputs(USAGE, err);
    return 2;
  }

  int code = 0;
  char *message = NULL;
  if (!file_is_readable(opts.file)) {
    code = 2;
    size_t length = strlen(opts.file) + 64;
    message = malloc(length);
    if (message != NULL) {
      snprintf(message, length, "no_comments: read %s: %s\n", opts.file,
               strerror(errno));
    }
  } else {
    struct comment_location location;
    char *parse_error = NULL;
    code = find_first_comment(opts.file, &location.line, &location.column,
                              &parse_error);
    if (code == 1) {
      size_t length = strlen(opts.display) + 64;
      message = malloc(length);
      if (message != NULL) {
        snprintf(message, length, "%s:%u:%u: comments are not allowed\n",
                 opts.display, location.line, location.column);
      }
    } else if (code == 2) {
      const char *reason = parse_error != NULL ? parse_error : "parse error";
      size_t length = strlen(reason) + 32;
      message = malloc(length);
      if (message != NULL) {
        snprintf(message, length, "no_comments: %s\n", reason);
      }
      free(parse_error);
    }
  }

  if (code == 0) {
    if (opts.log_path != NULL) {
      if (!write_verdict(opts.log_path, opts.exit_path, 0, "")) {
        fprintf(err, "no_comments: %s\n", strerror(errno));
        return 2;
      }
    }
    return 0;
  }

  if (message == NULL) {
    fputs("no_comments: out of memory\n", err);
    return 2;
  }

  if (opts.log_path != NULL) {
    if (!write_verdict(opts.log_path, opts.exit_path, code, message)) {
      fprintf(err, "no_comments: %s\n", strerror(errno));
      free(message);
      return 2;
    }
    free(message);
    return 0;
  }

  if (code == 1) {
    fputs(message, out);
    free(message);
    return 1;
  }
  fputs(message, err);
  free(message);
  return 2;
}

#ifndef NO_COMMENTS_TEST
int main(int argc, char **argv) {
  return run(argc, argv, stdout, stderr);
}
#endif
