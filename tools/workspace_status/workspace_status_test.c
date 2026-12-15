/*
 * Hermetic CLI tests for the Bazel workspace status adapter.
 *
 * Each case runs the compiled //tools/workspace_status:workspace_status binary
 * against temporary repositories created with the vendored Git binary and
 * synchronised to local bare remotes through the fake SSH helper. The child
 * environment isolates Git configuration and forbids host git/ssh lookups.
 */
#define _GNU_SOURCE

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#define UNSTAMPED_TAG "v0.0.0"
#define UNSTAMPED_COMMIT "0000000000000000000000000000000000000000"

static char *status_binary;
static char *git_binary;
static char *fake_ssh_binary;

#define CHECK(cond, ...) do { \
	if (!(cond)) { \
		fprintf(stderr, "FAIL %s:%d: ", __FILE__, __LINE__); \
		fprintf(stderr, __VA_ARGS__); \
		fprintf(stderr, "\n"); \
		return -1; \
	} \
} while (0)

static int contains(const char *text, const char *needle)
{
	return strstr(text, needle) != NULL;
}

static int join_path(char *dst, size_t size, const char *parent,
		     const char *child)
{
	int written = snprintf(dst, size, "%s/%s", parent, child);
	return written >= 0 && (size_t)written < size ? 0 : -1;
}

static int write_file(const char *path, const char *content)
{
	FILE *file = fopen(path, "wb");
	size_t length = strlen(content);
	int ok;

	if (!file)
		return -1;
	ok = fwrite(content, 1, length, file) == length;
	if (fclose(file) != 0)
		ok = 0;
	return ok ? 0 : -1;
}

static void remove_tree(const char *path)
{
	struct stat info;

	if (lstat(path, &info) < 0)
		return;
	if (!S_ISDIR(info.st_mode)) {
		unlink(path);
		return;
	}
	{
		DIR *dir = opendir(path);
		struct dirent *entry;

		if (dir) {
			while ((entry = readdir(dir)) != NULL) {
				char child[PATH_MAX];

				if (strcmp(entry->d_name, ".") == 0 ||
				    strcmp(entry->d_name, "..") == 0)
					continue;
				if (join_path(child, sizeof(child), path,
					      entry->d_name) == 0)
					remove_tree(child);
			}
			closedir(dir);
		}
	}
	rmdir(path);
}

static char *make_temp_root(void)
{
	const char *tmp = getenv("TMPDIR");
	size_t size;
	char *root;

	if (!tmp || !*tmp)
		tmp = "/tmp";
	size = strlen(tmp) + 64;
	root = malloc(size);
	if (!root)
		return NULL;
	snprintf(root, size, "%s/workspace-status-test-XXXXXX", tmp);
	if (!mkdtemp(root)) {
		free(root);
		return NULL;
	}
	return root;
}

static int build_git_args(const char *repo, va_list args, char **argv,
			  int max_args)
{
	int argc = 0;

	if (max_args < 4)
		return -1;
	argv[argc++] = (char *)git_binary;
	argv[argc++] = (char *)"-C";
	argv[argc++] = (char *)repo;
	while (argc < max_args - 1) {
		const char *arg = va_arg(args, const char *);

		if (!arg)
			break;
		argv[argc++] = (char *)arg;
	}
	argv[argc] = NULL;
	return argc;
}

static int wait_for_child(pid_t pid)
{
	int status;

	if (waitpid(pid, &status, 0) < 0)
		return -1;
	if (WIFEXITED(status))
		return WEXITSTATUS(status);
	return -1;
}

static int run_git(const char *repo, ...)
{
	char *argv[64];
	va_list args;
	pid_t pid;

	va_start(args, repo);
	build_git_args(repo, args, argv, 64);
	va_end(args);

	pid = fork();
	if (pid < 0)
		return -1;
	if (pid == 0) {
		int devnull = open("/dev/null", O_WRONLY);

		if (devnull >= 0) {
			dup2(devnull, STDOUT_FILENO);
			dup2(devnull, STDERR_FILENO);
			close(devnull);
		}
		execv(git_binary, argv);
		_exit(127);
	}
	return wait_for_child(pid);
}

static int run_git_capture(const char *repo, char *out, size_t out_size, ...)
{
	char *argv[64];
	va_list args;
	int pipefd[2];
	pid_t pid;
	size_t total = 0;

	if (!out || out_size == 0)
		return -1;
	out[0] = '\0';

	va_start(args, out_size);
	build_git_args(repo, args, argv, 64);
	va_end(args);

	if (pipe(pipefd) < 0)
		return -1;
	pid = fork();
	if (pid < 0) {
		close(pipefd[0]);
		close(pipefd[1]);
		return -1;
	}
	if (pid == 0) {
		int devnull = open("/dev/null", O_WRONLY);

		close(pipefd[0]);
		dup2(pipefd[1], STDOUT_FILENO);
		close(pipefd[1]);
		if (devnull >= 0) {
			dup2(devnull, STDERR_FILENO);
			close(devnull);
		}
		execv(git_binary, argv);
		_exit(127);
	}

	close(pipefd[1]);
	while (total + 1 < out_size) {
		ssize_t count = read(pipefd[0], out + total,
				     out_size - 1 - total);
		if (count <= 0)
			break;
		total += (size_t)count;
	}
	if (total + 1 >= out_size) {
		char drain[256];

		while (read(pipefd[0], drain, sizeof(drain)) > 0)
			;
	}
	close(pipefd[0]);
	out[total] = '\0';
	while (total > 0 && (out[total - 1] == '\n' || out[total - 1] == '\r'))
		out[--total] = '\0';
	return wait_for_child(pid);
}

static int create_repo(const char *path)
{
	CHECK(mkdir(path, 0700) == 0, "mkdir(%s): %s", path, strerror(errno));
	CHECK(run_git(path, "init", "-b", "main", NULL) == 0,
	      "git init failed in %s", path);
	CHECK(run_git(path, "config", "user.name", "Workspace Status Test",
		      NULL) == 0,
	      "setting user.name failed");
	CHECK(run_git(path, "config", "user.email",
		      "status@example.com", NULL) == 0,
	      "setting user.email failed");
	return 0;
}

static int commit_file(const char *repo, const char *relative,
		       const char *content, const char *message)
{
	char path[PATH_MAX];

	CHECK(join_path(path, sizeof(path), repo, relative) == 0,
	      "path too long");
	CHECK(write_file(path, content) == 0, "writing %s failed", path);
	CHECK(run_git(repo, "add", "--", relative, NULL) == 0,
	      "git add %s failed", relative);
	CHECK(run_git(repo, "commit", "-m", message, NULL) == 0,
	      "git commit failed in %s", repo);
	return 0;
}

static int tag_annotated(const char *repo, const char *name)
{
	CHECK(run_git(repo, "tag", "-a", "-m", "release", name, NULL) == 0,
	      "annotated tag %s failed", name);
	return 0;
}

static int make_bare_remote(const char *path)
{
	CHECK(mkdir(path, 0700) == 0, "mkdir(%s): %s", path, strerror(errno));
	CHECK(run_git(path, "init", "--bare", "-b", "main", NULL) == 0,
	      "git init --bare failed in %s", path);
	return 0;
}

static int add_ssh_remote(const char *repo, const char *remote_name,
			  const char *bare_path)
{
	char url[PATH_MAX];
	int written = snprintf(url, sizeof(url),
			       "ssh://git@example.invalid%s", bare_path);

	CHECK(written >= 0 && (size_t)written < sizeof(url),
	      "SSH URL too long for %s", bare_path);
	CHECK(run_git(repo, "remote", "add", remote_name, url, NULL) == 0,
	      "git remote add %s failed", remote_name);
	return 0;
}

static int sync_remote(const char *repo, const char *root,
		       const char *bare_basename, const char *remote_name,
		       const char *tag)
{
	char bare_path[PATH_MAX];
	char tag_refspec[PATH_MAX];
	int written;

	CHECK(join_path(bare_path, sizeof(bare_path), root,
			bare_basename) == 0,
	      "path too long");
	CHECK(make_bare_remote(bare_path) == 0, "creating bare remote failed");
	CHECK(add_ssh_remote(repo, remote_name, bare_path) == 0,
	      "adding remote %s failed", remote_name);
	written = snprintf(tag_refspec, sizeof(tag_refspec),
			   "refs/tags/%s:refs/tags/%s", tag, tag);
	CHECK(written >= 0 && (size_t)written < sizeof(tag_refspec),
	      "tag refspec too long");
	CHECK(run_git(repo, "push", remote_name,
		      "refs/heads/main:refs/heads/main", tag_refspec,
		      NULL) == 0,
	      "git push %s failed", remote_name);
	return 0;
}

static void read_pipe(int fd, char *buf, size_t size)
{
	size_t used = 0;

	while (used + 1 < size) {
		ssize_t count = read(fd, buf + used, size - 1 - used);

		if (count <= 0)
			break;
		used += (size_t)count;
	}
	buf[used] = '\0';
	{
		char drain[256];

		while (read(fd, drain, sizeof(drain)) > 0)
			;
	}
	close(fd);
}

/* Run the status CLI in `dir`. `arg` is an optional single argument (NULL for
 * no arguments - the unstamped default). */
static int run_status(const char *dir, const char *arg, char *out,
		      size_t out_size, char *err, size_t err_size,
		      int *exit_code)
{
	int out_pipe[2], err_pipe[2];
	pid_t pid;

	if (pipe(out_pipe) < 0)
		return -1;
	if (pipe(err_pipe) < 0) {
		close(out_pipe[0]);
		close(out_pipe[1]);
		return -1;
	}

	pid = fork();
	if (pid < 0) {
		close(out_pipe[0]);
		close(out_pipe[1]);
		close(err_pipe[0]);
		close(err_pipe[1]);
		return -1;
	}
	if (pid == 0) {
		char *argv[3];

		close(out_pipe[0]);
		close(err_pipe[0]);
		dup2(out_pipe[1], STDOUT_FILENO);
		dup2(err_pipe[1], STDERR_FILENO);
		close(out_pipe[1]);
		close(err_pipe[1]);

		if (chdir(dir) != 0)
			_exit(126);
		argv[0] = status_binary;
		argv[1] = (char *)arg;
		argv[2] = NULL;
		if (!arg)
			argv[1] = NULL;
		execv(status_binary, argv);
		_exit(127);
	}

	close(out_pipe[1]);
	close(err_pipe[1]);
	read_pipe(out_pipe[0], out, out_size);
	read_pipe(err_pipe[0], err, err_size);
	*exit_code = wait_for_child(pid);
	return 0;
}

static int test_unstamped_default(const char *root)
{
	char out[256], err[256];
	int exit_code = -1;
	char expected[256];

	CHECK(run_status(root, NULL, out, sizeof(out), err, sizeof(err),
			 &exit_code) == 0,
	      "running workspace_status failed");
	CHECK(exit_code == 0, "exit code = %d, want 0; stderr: %s",
	      exit_code, err);
	snprintf(expected, sizeof(expected),
		 "STABLE_GIT_TAG %s\nSTABLE_GIT_COMMIT %s\n",
		 UNSTAMPED_TAG, UNSTAMPED_COMMIT);
	CHECK(strcmp(out, expected) == 0, "stdout = '%s', want '%s'", out,
	      expected);
	CHECK(err[0] == '\0', "stderr = '%s', want empty", err);
	return 0;
}

static int test_stamped_success(const char *root)
{
	char repo[PATH_MAX];
	char head[128], out[256], err[4096], expected[256];
	int exit_code = -1;

	CHECK(join_path(repo, sizeof(repo), root, "repo") == 0,
	      "path too long");
	CHECK(create_repo(repo) == 0, "creating repo failed");
	CHECK(commit_file(repo, "file.txt", "hello\n", "initial") == 0,
	      "committing failed");
	CHECK(tag_annotated(repo, "v1.2.3") == 0, "tagging failed");
	CHECK(sync_remote(repo, root, "origin.git", "origin", "v1.2.3") == 0,
	      "syncing origin failed");
	CHECK(sync_remote(repo, root, "github.git", "github", "v1.2.3") == 0,
	      "syncing github failed");
	CHECK(run_git_capture(repo, head, sizeof(head), "rev-parse", "HEAD",
			      NULL) == 0,
	      "reading HEAD failed");

	CHECK(run_status(repo, "--stamped", out, sizeof(out), err,
			 sizeof(err), &exit_code) == 0,
	      "running workspace_status failed");
	CHECK(exit_code == 0, "exit code = %d, want 0; stderr: %s",
	      exit_code, err);
	snprintf(expected, sizeof(expected),
		 "STABLE_GIT_TAG v1.2.3\nSTABLE_GIT_COMMIT %s\n", head);
	CHECK(strcmp(out, expected) == 0, "stdout = '%s', want '%s'", out,
	      expected);
	CHECK(err[0] == '\0', "stderr = '%s', want empty", err);
	return 0;
}

static int test_stamped_dirty_worktree(const char *root)
{
	char repo[PATH_MAX];
	char dirty_path[PATH_MAX], out[4096], err[4096];
	int exit_code = -1;

	CHECK(join_path(repo, sizeof(repo), root, "repo") == 0,
	      "path too long");
	CHECK(create_repo(repo) == 0, "creating repo failed");
	CHECK(commit_file(repo, "file.txt", "hello\n", "initial") == 0,
	      "committing failed");
	CHECK(tag_annotated(repo, "v1.0.0") == 0, "tagging failed");
	CHECK(sync_remote(repo, root, "origin.git", "origin", "v1.0.0") == 0,
	      "syncing origin failed");
	CHECK(join_path(dirty_path, sizeof(dirty_path), repo,
			"untracked.txt") == 0,
	      "path too long");
	CHECK(write_file(dirty_path, "dirty\n") == 0,
	      "writing untracked file failed");

	CHECK(run_status(repo, "--stamped", out, sizeof(out), err,
			 sizeof(err), &exit_code) == 0,
	      "running workspace_status failed");
	CHECK(exit_code != 0, "exit code = 0, want nonzero; stdout: %s", out);
	CHECK(!contains(out, "STABLE_"),
	      "stdout must not contain STABLE_ lines on failure: %s", out);
	CHECK(contains(err, "working tree is not clean"),
	      "stderr missing cleanliness failure: %s", err);
	return 0;
}

static int test_stamped_missing_tag(const char *root)
{
	char repo[PATH_MAX];
	char out[4096], err[4096];
	int exit_code = -1;

	CHECK(join_path(repo, sizeof(repo), root, "repo") == 0,
	      "path too long");
	CHECK(create_repo(repo) == 0, "creating repo failed");
	CHECK(commit_file(repo, "file.txt", "hello\n", "initial") == 0,
	      "committing failed");
	{
		char bare[PATH_MAX];

		CHECK(join_path(bare, sizeof(bare), root, "origin.git") ==
			      0,
		      "path too long");
		CHECK(make_bare_remote(bare) == 0, "creating bare failed");
		CHECK(add_ssh_remote(repo, "origin", bare) == 0,
		      "adding remote failed");
	}

	CHECK(run_status(repo, "--stamped", out, sizeof(out), err,
			 sizeof(err), &exit_code) == 0,
	      "running workspace_status failed");
	CHECK(exit_code != 0, "exit code = 0, want nonzero; stdout: %s", out);
	CHECK(!contains(out, "STABLE_"),
	      "stdout must not contain STABLE_ lines on failure: %s", out);
	CHECK(contains(err, "tag"), "stderr missing tag failure: %s", err);
	return 0;
}

static int test_invalid_flag(const char *root)
{
	char out[256], err[256];
	int exit_code = -1;

	CHECK(run_status(root, "--bogus", out, sizeof(out), err,
			 sizeof(err), &exit_code) == 0,
	      "running workspace_status failed");
	CHECK(exit_code != 0, "exit code = 0, want nonzero");
	CHECK(out[0] == '\0', "stdout = '%s', want empty", out);
	CHECK(contains(err, "usage"), "stderr missing usage: %s", err);
	return 0;
}

struct test_case {
	const char *name;
	int (*run)(const char *root);
};

static char *resolve_runfile(const char *env_name, const char *suffix)
{
	const char *rlocation = getenv(env_name);
	const char *srcdir = getenv("TEST_SRCDIR");
	const char *workspace = getenv("TEST_WORKSPACE");

	if (rlocation && *rlocation) {
		if (rlocation[0] == '/' && access(rlocation, X_OK) == 0)
			return strdup(rlocation);
		if (srcdir && *srcdir) {
			size_t size = strlen(srcdir) + strlen(rlocation) + 2;
			char *candidate = malloc(size);

			if (!candidate)
				return NULL;
			snprintf(candidate, size, "%s/%s", srcdir, rlocation);
			if (access(candidate, X_OK) == 0)
				return candidate;
			free(candidate);
		}
		if (access(rlocation, X_OK) == 0)
			return strdup(rlocation);
	}
	if (srcdir && workspace && *srcdir && *workspace && suffix) {
		size_t size = strlen(srcdir) + strlen(workspace) + strlen(suffix)
			      + 2;
		char *candidate = malloc(size);

		if (!candidate)
			return NULL;
		snprintf(candidate, size, "%s/%s/%s", srcdir, workspace,
			 suffix);
		if (access(candidate, X_OK) == 0)
			return candidate;
		free(candidate);
	}
	return NULL;
}

static char *resolve_binary(const char *env_name, const char *suffix)
{
	char *resolved = resolve_runfile(env_name, suffix);

	if (resolved)
		return resolved;
	return NULL;
}

/*
 * The vendored Git binary is compiled with GIT_EXEC_PATH=/bin. Point child
 * subcommand lookups at the vendored binary's directory so no host git is
 * ever executed.
 */
static void set_vendored_exec_path(const char *git_binary)
{
	char *directory = strdup(git_binary);
	char *slash;

	if (!directory)
		return;
	slash = strrchr(directory, '/');
	if (!slash) {
		free(directory);
		return;
	}
	if (slash == directory)
		directory[1] = '\0';
	else
		*slash = '\0';
	setenv("GIT_EXEC_PATH", directory, 1);
	free(directory);
}

int main(void)
{
	static const struct test_case cases[] = {
		{ "unstamped_default", test_unstamped_default },
		{ "stamped_success", test_stamped_success },
		{ "stamped_dirty_worktree", test_stamped_dirty_worktree },
		{ "stamped_missing_tag", test_stamped_missing_tag },
		{ "invalid_flag", test_invalid_flag },
	};
	size_t i;
	int failed = 0;
	char *home_root;

	status_binary = resolve_binary("WORKSPACE_STATUS_RLOCATION",
				       "tools/workspace_status/workspace_status");
	if (!status_binary) {
		fprintf(stderr,
			"could not resolve workspace_status binary (rlocation/runfiles)\n");
		return 1;
	}
	git_binary = resolve_binary("GIT_RLOCATION", "third_party/git/git");
	if (!git_binary) {
		fprintf(stderr,
			"could not resolve vendored git binary (rlocation/runfiles)\n");
		return 1;
	}
	fake_ssh_binary = resolve_binary("FAKE_SSH_RLOCATION",
					 "third_party/git/provenance_fake_ssh");
	if (!fake_ssh_binary) {
		fprintf(stderr, "could not resolve fake SSH helper\n");
		return 1;
	}

	home_root = make_temp_root();
	if (!home_root) {
		fprintf(stderr, "could not create HOME temp directory\n");
		return 1;
	}
	setenv("HOME", home_root, 1);
	setenv("GIT_CONFIG_NOSYSTEM", "1", 1);
	setenv("GIT_CONFIG_GLOBAL", "/dev/null", 1);
	setenv("GIT_TERMINAL_PROMPT", "0", 1);
	unsetenv("GIT_CONFIG");
	unsetenv("GIT_DIR");
	unsetenv("GIT_WORK_TREE");
	unsetenv("GIT_PREFIX");
	unsetenv("GIT_IMPLICIT_WORK_TREE");
	unsetenv("GIT_INDEX_FILE");
	unsetenv("GIT_OBJECT_DIRECTORY");
	unsetenv("GIT_ALTERNATE_OBJECT_DIRECTORIES");
	unsetenv("GIT_SSH_COMMAND");
	setenv("GIT_SSH", fake_ssh_binary, 1);
	setenv("GIT_SSH_VARIANT", "ssh", 1);
	setenv("PROVENANCE_FAKE_SSH_GIT", git_binary, 1);
	set_vendored_exec_path(git_binary);
	/* Prove fixtures and adapter never fall back to host git/ssh. */
	setenv("PATH", "/nonexistent", 1);

	for (i = 0; i < sizeof(cases) / sizeof(cases[0]); i++) {
		pid_t pid = fork();
		int status;

		if (pid < 0) {
			fprintf(stderr, "FORK FAIL %s: %s\n", cases[i].name,
				strerror(errno));
			failed++;
			continue;
		}
		if (pid == 0) {
			char *root = make_temp_root();
			int result;

			if (!root)
				_exit(2);
			result = cases[i].run(root);
			remove_tree(root);
			free(root);
			_exit(result == 0 ? 0 : 1);
		}
		if (waitpid(pid, &status, 0) < 0) {
			fprintf(stderr, "WAIT FAIL %s: %s\n", cases[i].name,
				strerror(errno));
			failed++;
		} else if (WIFEXITED(status) && WEXITSTATUS(status) == 0) {
			printf("PASS %s\n", cases[i].name);
		} else if (WIFSIGNALED(status)) {
			fprintf(stderr, "FAIL %s: killed by signal %d\n",
				cases[i].name, WTERMSIG(status));
			failed++;
		} else {
			fprintf(stderr, "FAIL %s: exit status %d\n",
				cases[i].name,
				WIFEXITED(status) ? WEXITSTATUS(status) : -1);
			failed++;
		}
	}

	remove_tree(home_root);
	free(home_root);
	free(status_binary);
	free(git_binary);
	free(fake_ssh_binary);

	if (failed > 0) {
		fprintf(stderr, "%d test case(s) failed\n", failed);
		return 1;
	}
	printf("All %zu workspace_status test cases passed.\n",
	       sizeof(cases) / sizeof(cases[0]));
	return 0;
}
