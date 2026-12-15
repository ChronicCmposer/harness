#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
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
    char buffer[4096];
    rewind(expected_code == 1 ? out_file : err_file);
    FILE *selected = expected_code == 1 ? out_file : err_file;
    size_t read_count = fread(buffer, 1, sizeof(buffer) - 1, selected);
    buffer[read_count] = '\0';
    expect_contains(name, buffer, expected_text);
  }
  fclose(out_file);
  fclose(err_file);
  free(path);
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
  run_case(directory, "string.c",
           "const char *s = \"// not a comment\";\n", 0, NULL);
  run_case(directory, "suffix.c", "int x; // note\n", 1,
           ":1:8: comments are not allowed");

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
  fclose(out_file);
  fclose(err_file);
  free(dirty);

  return failures == 0 ? 0 : 1;
}
