#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int run(int argc, char **argv, FILE *out, FILE *err);

static int failures = 0;

static char *write_file(const char *directory, const char *name,
                        const char *content) {
  size_t length = strlen(directory) + strlen(name) + 2;
  char *path = malloc(length);
  snprintf(path, length, "%s/%s", directory, name);
  FILE *file = fopen(path, "wb");
  if (file == NULL) {
    fprintf(stderr, "cannot open %s\n", path);
    exit(2);
  }
  fputs(content, file);
  fclose(file);
  return path;
}

static void expect_code(const char *label, int actual, int expected) {
  if (actual != expected) {
    fprintf(stderr, "FAIL %s: got %d, want %d\n", label, actual, expected);
    failures++;
  }
}

static void expect_contains(const char *label, const char *haystack,
                            const char *needle) {
  if (strstr(haystack, needle) == NULL) {
    fprintf(stderr, "FAIL %s: missing %s in %s\n", label, needle, haystack);
    failures++;
  }
}

static char *read_stream(FILE *stream) {
  char *buffer = malloc(4096);
  if (buffer == NULL) {
    fprintf(stderr, "out of memory\n");
    exit(2);
  }
  rewind(stream);
  size_t count = fread(buffer, 1, 4095, stream);
  buffer[count] = '\0';
  return buffer;
}

static void run_case(const char *directory, const char *name,
                     const char *content, int expected_code,
                     const char *expected_text) {
  char *path = write_file(directory, name, content);
  FILE *out_file = tmpfile();
  FILE *err_file = tmpfile();
  if (out_file == NULL || err_file == NULL) {
    fprintf(stderr, "cannot create temp streams\n");
    exit(2);
  }
  char *argv[] = {"no_comments", path, NULL};
  int code = run(2, argv, out_file, err_file);
  expect_code(name, code, expected_code);
  if (expected_text != NULL) {
    FILE *selected = expected_code == 1 ? out_file : err_file;
    char *text = read_stream(selected);
    expect_contains(name, text, expected_text);
    free(text);
  }
  fclose(out_file);
  fclose(err_file);
  free(path);
}

static void test_display_name(const char *directory) {
  char *path = write_file(directory, "display.c", "int x; // note\n");
  FILE *out_file = tmpfile();
  FILE *err_file = tmpfile();
  char *argv[] = {"no_comments", "--name", "tools/lint/display.c", path, NULL};
  int code = run(4, argv, out_file, err_file);
  expect_code("display-name", code, 1);
  char *text = read_stream(out_file);
  expect_contains("display-name", text, "tools/lint/display.c:1:8: comments are not allowed");
  free(text);
  fclose(out_file);
  fclose(err_file);
  free(path);
}

static void test_verdict_mode(const char *directory) {
  char log_path[512];
  char exit_path[512];
  snprintf(log_path, sizeof(log_path), "%s/log.txt", directory);
  snprintf(exit_path, sizeof(exit_path), "%s/exit.txt", directory);
  char *dirty = write_file(directory, "verdict.c", "int x; // note\n");
  FILE *out_file = tmpfile();
  FILE *err_file = tmpfile();
  char *argv[] = {"no_comments", "--log", log_path, "--exit-code", exit_path,
                  "--name", "display.c", dirty, NULL};
  int code = run(8, argv, out_file, err_file);
  expect_code("verdict-mode", code, 0);
  FILE *verdict = fopen(exit_path, "rb");
  if (verdict == NULL) {
    fprintf(stderr, "FAIL verdict-mode: missing exit file\n");
    failures++;
  } else {
    int verdict_code = -1;
    if (fscanf(verdict, "%d", &verdict_code) != 1) {
      verdict_code = -1;
    }
    fclose(verdict);
    expect_code("verdict-code", verdict_code, 1);
  }
  FILE *log = fopen(log_path, "rb");
  if (log == NULL) {
    fprintf(stderr, "FAIL verdict-mode: missing log file\n");
    failures++;
  } else {
    char *text = read_stream(log);
    expect_contains("verdict-log", text, "display.c:1:8: comments are not allowed");
    free(text);
    fclose(log);
  }
  fclose(out_file);
  fclose(err_file);
  free(dirty);

  char *clean = write_file(directory, "verdict_clean.c", "int x;\n");
  snprintf(log_path, sizeof(log_path), "%s/clean_log.txt", directory);
  snprintf(exit_path, sizeof(exit_path), "%s/clean_exit.txt", directory);
  out_file = tmpfile();
  err_file = tmpfile();
  char *clean_argv[] = {"no_comments", "--log", log_path, "--exit-code", exit_path,
                        clean, NULL};
  code = run(6, clean_argv, out_file, err_file);
  expect_code("verdict-clean-mode", code, 0);
  verdict = fopen(exit_path, "rb");
  if (verdict == NULL) {
    fprintf(stderr, "FAIL verdict-clean-mode: missing exit file\n");
    failures++;
  } else {
    int verdict_code = -1;
    if (fscanf(verdict, "%d", &verdict_code) != 1) {
      verdict_code = -1;
    }
    fclose(verdict);
    expect_code("verdict-clean-code", verdict_code, 0);
  }
  fclose(out_file);
  fclose(err_file);
  free(clean);
}

static void test_usage_errors(const char *directory) {
  char *path = write_file(directory, "usage.c", "int x;\n");
  char *no_args[] = {"no_comments", NULL};
  char *unknown_flag[] = {"no_comments", "--quiet", path, NULL};
  char *log_only[] = {"no_comments", "--log", "log", path, NULL};
  char *exit_only[] = {"no_comments", "--exit-code", "exit", path, NULL};
  char *extra[] = {"no_comments", path, path, NULL};
  struct {
    const char *label;
    int argc;
    char **argv;
  } cases[] = {
      {"no-args", 1, no_args},
      {"unknown-flag", 3, unknown_flag},
      {"log-only", 4, log_only},
      {"exit-only", 4, exit_only},
      {"extra-positional", 3, extra},
  };
  for (size_t i = 0; i < sizeof(cases) / sizeof(cases[0]); i++) {
    FILE *out_file = tmpfile();
    FILE *err_file = tmpfile();
    int code = run(cases[i].argc, cases[i].argv, out_file, err_file);
    expect_code(cases[i].label, code, 2);
    char *text = read_stream(err_file);
    expect_contains(cases[i].label, text, "usage: no_comments");
    free(text);
    fclose(out_file);
    fclose(err_file);
  }
  free(path);
}

static void test_read_error(const char *directory) {
  char missing[512];
  snprintf(missing, sizeof(missing), "%s/missing.c", directory);
  FILE *out_file = tmpfile();
  FILE *err_file = tmpfile();
  char *argv[] = {"no_comments", missing, NULL};
  int code = run(2, argv, out_file, err_file);
  expect_code("read-error", code, 2);
  char *text = read_stream(err_file);
  expect_contains("read-error", text, "no_comments: read ");
  free(text);
  fclose(out_file);
  fclose(err_file);
}

int main(void) {
  char directory[] = "/tmp/no_comments_test_XXXXXX";
  if (mkdtemp(directory) == NULL) {
    fprintf(stderr, "mkdtemp failed\n");
    return 2;
  }

  run_case(directory, "clean.c", "int main(void) { return 0; }\n", 0, NULL);
  run_case(directory, "line.c", "// hi\nint x;\n", 1,
           ":1:1: comments are not allowed");
  run_case(directory, "block.c", "int x;\n/* block */\n", 1,
           ":2:1: comments are not allowed");
  run_case(directory, "unterminated.c", "int x;\n/* open\nstill open\n", 1,
           ":2:1: comments are not allowed");
  run_case(directory, "string.c",
           "const char *s = \"// not a comment\";\nconst char *t = \"/* no */\";\n",
           0, NULL);
  run_case(directory, "char.c",
           "char a = '/'; char b = '\"'; char c = '*';\n", 0, NULL);
  run_case(directory, "escaped_string.c",
           "const char *s = \"quote \\\" // still string\";\n", 0, NULL);
  run_case(directory, "suffix.c", "int x; // note\n", 1,
           ":1:8: comments are not allowed");
  run_case(directory, "c23.c",
           "constexpr int x = 1'000; int y = x;\n", 0, NULL);

  test_display_name(directory);
  test_verdict_mode(directory);
  test_usage_errors(directory);
  test_read_error(directory);

  return failures == 0 ? 0 : 1;
}
