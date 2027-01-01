use std::os::raw::{c_char, c_int, c_void};

pub type ToolExecutorCallback = Option<
    unsafe extern "C-unwind" fn(
        user_data: *mut c_void,
        tool_name: *const c_char,
        arguments_json: *const c_char,
        request_metadata_json: *const c_char,
        out_is_error: *mut c_int,
    ) -> *const c_char,
>;

pub type EventReplayCallback = Option<
    unsafe extern "C-unwind" fn(
        user_data: *mut c_void,
        request_json: *const c_char,
        out_result_json: *mut *const c_char,
        out_error_message: *mut *const c_char,
    ) -> c_int,
>;

#[repr(C)]
pub struct LibmcpServerOptions {
    pub bind_address: *const c_char,
    pub port: u16,
    pub tools_json: *const c_char,
    pub tool_executor: ToolExecutorCallback,
    pub events_json: *const c_char,
    pub event_replay: EventReplayCallback,
    pub mdns_service_type: *const c_char,
    pub mdns_instance_name: *const c_char,
    pub mdns_host_name: *const c_char,
    pub mdns_txt_json: *const c_char,
    pub user_data: *mut c_void,
    pub max_concurrent_tool_calls: u32,
    pub shutdown_timeout_ms: u32,
    pub max_request_body_bytes: u64,
    pub instructions: *const c_char,
}
