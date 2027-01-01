#ifndef LIBMCP_H
#define LIBMCP_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum libmcp_status {
    LIBMCP_STATUS_OK = 0,
    LIBMCP_STATUS_INVALID_ARGUMENT = 1,
    LIBMCP_STATUS_CONFIG = 2,
    LIBMCP_STATUS_RUNTIME = 3,
    LIBMCP_STATUS_PANIC = 4
} libmcp_status;

typedef struct libmcp_server libmcp_server;

typedef const char *(*libmcp_tool_executor)(
    void *user_data,
    const char *tool_name,
    const char *arguments_json,
    const char *request_metadata_json,
    int *out_is_error);

typedef int (*libmcp_event_replay_callback)(
    void *user_data,
    const char *request_json,
    const char **out_result_json,
    const char **out_error_message);

typedef struct libmcp_server_options {
    const char *bind_address;
    uint16_t port;
    const char *tools_json;
    libmcp_tool_executor tool_executor;
    const char *events_json;
    libmcp_event_replay_callback event_replay;
    const char *mdns_service_type;
    const char *mdns_instance_name;
    const char *mdns_host_name;
    const char *mdns_txt_json;
    void *user_data;
    uint32_t max_concurrent_tool_calls;
    uint32_t shutdown_timeout_ms;
    uint64_t max_request_body_bytes;
    const char *instructions;
} libmcp_server_options;

libmcp_status libmcp_server_new(
    const libmcp_server_options *options,
    libmcp_server **out_server,
    char **out_error_json);

libmcp_status libmcp_server_start(
    libmcp_server *server,
    uint16_t *out_port,
    char **out_error_json);

libmcp_status libmcp_server_port(
    const libmcp_server *server,
    uint16_t *out_port,
    char **out_error_json);

libmcp_status libmcp_server_stop(
    libmcp_server *server,
    char **out_error_json);

libmcp_status libmcp_server_publish_event(
    libmcp_server *server,
    const char *record_json,
    char **out_error_json);

void libmcp_server_free(libmcp_server *server);

void libmcp_string_free(char *text);

#ifdef __cplusplus
}
#endif

#endif
