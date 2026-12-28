#ifndef LIBHARNESS_H
#define LIBHARNESS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct libharness_agent libharness_agent;

typedef int libharness_status;

#define LIBHARNESS_STATUS_OK 0
#define LIBHARNESS_STATUS_INVALID_ARGUMENT 1
#define LIBHARNESS_STATUS_CONFIG 2
#define LIBHARNESS_STATUS_RUNTIME 3
#define LIBHARNESS_STATUS_PANIC 4

#define LIBHARNESS_EVENT_TEXT 0
#define LIBHARNESS_EVENT_REASONING 1
#define LIBHARNESS_EVENT_TOOL_CALL_STARTED 2
#define LIBHARNESS_EVENT_TOOL_CALL_FINISHED 3
#define LIBHARNESS_EVENT_TURN_FINISHED 4
#define LIBHARNESS_EVENT_CONTEXT_PRUNED 5

#define LIBHARNESS_READ_LINE 0
#define LIBHARNESS_READ_EOF 1
#define LIBHARNESS_READ_SHUTDOWN 2
#define LIBHARNESS_READ_ERROR 3

#define LIBHARNESS_STREAM_STDOUT 0
#define LIBHARNESS_STREAM_STDERR 1

typedef const char *(*libharness_tool_executor)(
    void *user_data,
    const char *tool_name,
    const char *arguments_json,
    int *out_is_error);

typedef void (*libharness_observer_callback)(
    void *user_data,
    int event_type,
    const char *payload_json);

typedef int (*libharness_policy_callback)(
    void *user_data,
    const char *tool_call_json,
    const char **out_deny_reason);

typedef int (*libharness_line_read_callback)(
    void *user_data,
    const char **out_text);

typedef int (*libharness_output_write_callback)(
    void *user_data,
    int stream,
    const char *bytes,
    size_t length);

typedef int (*libharness_is_tty_callback)(void *user_data);

typedef int (*libharness_clear_screen_callback)(void *user_data);

typedef const char *(*libharness_external_message_next_callback)(void *user_data);

typedef int (*libharness_external_message_ack_callback)(
    void *user_data,
    const char *message_id);

typedef void (*libharness_external_message_wake_callback)(
    void *user_data,
    int wake_fd);

typedef struct libharness_session_io {
    libharness_line_read_callback read_line;
    libharness_output_write_callback write_output;
    libharness_is_tty_callback is_tty;
    libharness_clear_screen_callback clear_screen;
} libharness_session_io;

typedef struct libharness_agent_options {
    const char *config_json;
    const char *tools_json;
    libharness_tool_executor tool_executor;
    libharness_observer_callback observer;
    libharness_policy_callback policy;
    void *user_data;
    const char *initial_context;
} libharness_agent_options;

typedef struct libharness_session_options {
    const char *config_json;
    const char *tools_json;
    libharness_tool_executor tool_executor;
    libharness_observer_callback observer_tee;
    libharness_policy_callback policy;
    void *user_data;
    const char *initial_context;
    const char *program_label;
    const char *one_shot_prompt;
    const char *redaction_secrets_json;
    const libharness_session_io *io;
    const char *build_info_json;
    const char *config_path;
    libharness_external_message_next_callback external_message_next;
    libharness_external_message_ack_callback external_message_ack;
    libharness_external_message_wake_callback external_message_wake;
} libharness_session_options;

libharness_status libharness_agent_new(
    const libharness_agent_options *options,
    libharness_agent **out_agent,
    char **out_error_json);

libharness_status libharness_agent_run_turn(
    libharness_agent *agent,
    const char *user_content,
    char **out_report_json,
    char **out_error_json);

libharness_status libharness_session_run(
    const libharness_session_options *options,
    int *out_exit_code,
    char **out_error_json);

libharness_status libharness_config_load(
    const char *app_dir,
    const char *config_path,
    int bootstrap,
    char **out_config_json,
    char **out_error_json);

libharness_status libharness_config_resolve_path(
    const char *app_dir,
    const char *config_path,
    char **out_path,
    char **out_error_json);

char *libharness_build_info(void);

void libharness_agent_free(libharness_agent *agent);

void libharness_string_free(char *text);

#ifdef __cplusplus
}
#endif

#endif
