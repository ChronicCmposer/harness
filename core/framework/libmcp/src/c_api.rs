use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::json;

use crate::error::{
    ApiError, STATUS_CONFIG, STATUS_INVALID_ARGUMENT, STATUS_OK, STATUS_PANIC, STATUS_RUNTIME,
};
use crate::events::{EventDefinitions, validate_publish_record};
use crate::ffi::LibmcpServerOptions;
use crate::options::{ServerConfig, parse_options, required_utf8};
use crate::server::{self, RunningServer};
use crate::tools::CallbackGate;

const INTERNAL_ERROR_JSON: &str =
    "{\"error\":{\"code\":\"panic\",\"message\":\"internal error\",\"status\":4}}";

pub struct LibmcpServer {
    inner: Mutex<ServerState>,
    gate: Arc<CallbackGate>,
    events: EventDefinitions,
}

enum ServerState {
    Created(Box<ServerConfig>),
    Running(RunningServer),
    Stopped,
}

fn lock_state(server: &LibmcpServer) -> MutexGuard<'_, ServerState> {
    server
        .inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn ffi_guard<T>(f: impl FnOnce() -> Result<T, ApiError>) -> Result<T, ApiError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(result) => result,
        Err(_) => Err(ApiError::panic("internal panic")),
    }
}

fn status_code(status: c_int) -> &'static str {
    match status {
        STATUS_INVALID_ARGUMENT => "invalid_argument",
        STATUS_CONFIG => "config",
        STATUS_RUNTIME => "runtime",
        STATUS_PANIC => "panic",
        _ => "error",
    }
}

fn error_json(status: c_int, message: &str) -> String {
    json!({
        "error": {
            "status": status,
            "code": status_code(status),
            "message": message,
        }
    })
    .to_string()
}

fn into_c_string(text: String) -> *mut c_char {
    match CString::new(text) {
        Ok(value) => value.into_raw(),
        Err(_) => CString::new(INTERNAL_ERROR_JSON)
            .map(|value| value.into_raw())
            .unwrap_or(ptr::null_mut()),
    }
}

fn clear_out_error(out_error_json: *mut *mut c_char) {
    if !out_error_json.is_null() {
        unsafe { *out_error_json = ptr::null_mut() };
    }
}

fn write_error_json(out_error_json: *mut *mut c_char, status: c_int, message: &str) {
    if out_error_json.is_null() {
        return;
    }
    let pointer = into_c_string(error_json(status, message));
    unsafe { *out_error_json = pointer };
}

unsafe fn new_ffi(
    options: *const LibmcpServerOptions,
    out_server: *mut *mut LibmcpServer,
) -> Result<(), ApiError> {
    if options.is_null() {
        return Err(ApiError::invalid_argument("options must not be null"));
    }
    if out_server.is_null() {
        return Err(ApiError::invalid_argument("out_server must not be null"));
    }
    let gate = Arc::new(CallbackGate::new());
    let config = unsafe { parse_options(&*options, Arc::clone(&gate)) }?;
    let events = config.events.clone();
    let server = Box::new(LibmcpServer {
        inner: Mutex::new(ServerState::Created(Box::new(config))),
        gate,
        events,
    });
    unsafe { *out_server = Box::into_raw(server) };
    Ok(())
}

unsafe fn start_ffi(
    server: *mut LibmcpServer,
    out_port: *mut u16,
) -> Result<(), ApiError> {
    if server.is_null() {
        return Err(ApiError::invalid_argument("server must not be null"));
    }
    if out_port.is_null() {
        return Err(ApiError::invalid_argument("out_port must not be null"));
    }
    let server = unsafe { &*server };
    let mut guard = lock_state(server);
    let state = std::mem::replace(&mut *guard, ServerState::Stopped);
    match state {
        ServerState::Created(config) => {
            match server::start((*config).clone(), Arc::clone(&server.gate)) {
                Ok(running) => {
                    let port = running.port();
                    *guard = ServerState::Running(running);
                    unsafe { *out_port = port };
                    Ok(())
                }
                Err(error) => {
                    *guard = ServerState::Created(config);
                    Err(error)
                }
            }
        }
        ServerState::Running(running) => {
            *guard = ServerState::Running(running);
            Err(ApiError::runtime("server is already running"))
        }
        ServerState::Stopped => {
            *guard = ServerState::Stopped;
            Err(ApiError::runtime("server has already been stopped"))
        }
    }
}

unsafe fn port_ffi(
    server: *mut LibmcpServer,
    out_port: *mut u16,
) -> Result<(), ApiError> {
    if server.is_null() {
        return Err(ApiError::invalid_argument("server must not be null"));
    }
    if out_port.is_null() {
        return Err(ApiError::invalid_argument("out_port must not be null"));
    }
    let server = unsafe { &*server };
    let guard = lock_state(server);
    match &*guard {
        ServerState::Running(running) => {
            let port = running.port();
            drop(guard);
            unsafe { *out_port = port };
            Ok(())
        }
        ServerState::Created(_) => Err(ApiError::runtime("server is not running")),
        ServerState::Stopped => Err(ApiError::runtime("server is stopped")),
    }
}

unsafe fn stop_ffi(server: *mut LibmcpServer) -> Result<(), ApiError> {
    if server.is_null() {
        return Err(ApiError::invalid_argument("server must not be null"));
    }
    let server = unsafe { &*server };
    let mut guard = lock_state(server);
    let state = std::mem::replace(&mut *guard, ServerState::Stopped);
    match state {
        ServerState::Running(running) => running.stop(),
        ServerState::Created(config) => {
            *guard = ServerState::Created(config);
            Ok(())
        }
        ServerState::Stopped => Ok(()),
    }
}

unsafe fn publish_event_ffi(
    server: *mut LibmcpServer,
    record_json: *const c_char,
) -> Result<(), ApiError> {
    if server.is_null() {
        return Err(ApiError::invalid_argument("server must not be null"));
    }
    let record = unsafe { required_utf8(record_json, "record_json") }?;
    let server = unsafe { &*server };
    {
        let guard = lock_state(server);
        match &*guard {
            ServerState::Running(_) => {}
            ServerState::Created(_) => {
                return Err(ApiError::runtime("server is not running"));
            }
            ServerState::Stopped => {
                return Err(ApiError::runtime("server is stopped"));
            }
        }
    }
    validate_publish_record(&record, &server.events)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_server_new(
    options: *const LibmcpServerOptions,
    out_server: *mut *mut LibmcpServer,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_server.is_null() {
        unsafe { *out_server = ptr::null_mut() };
    }
    clear_out_error(out_error_json);
    match ffi_guard(|| unsafe { new_ffi(options, out_server) }) {
        Ok(()) => STATUS_OK,
        Err(error) => {
            if !out_server.is_null() {
                unsafe { *out_server = ptr::null_mut() };
            }
            write_error_json(out_error_json, error.status, &error.message);
            error.status
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_server_start(
    server: *mut LibmcpServer,
    out_port: *mut u16,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_port.is_null() {
        unsafe { *out_port = 0 };
    }
    clear_out_error(out_error_json);
    match ffi_guard(|| unsafe { start_ffi(server, out_port) }) {
        Ok(()) => STATUS_OK,
        Err(error) => {
            if !out_port.is_null() {
                unsafe { *out_port = 0 };
            }
            write_error_json(out_error_json, error.status, &error.message);
            error.status
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_server_port(
    server: *const LibmcpServer,
    out_port: *mut u16,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_port.is_null() {
        unsafe { *out_port = 0 };
    }
    clear_out_error(out_error_json);
    match ffi_guard(|| unsafe { port_ffi(server.cast_mut(), out_port) }) {
        Ok(()) => STATUS_OK,
        Err(error) => {
            if !out_port.is_null() {
                unsafe { *out_port = 0 };
            }
            write_error_json(out_error_json, error.status, &error.message);
            error.status
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_server_stop(
    server: *mut LibmcpServer,
    out_error_json: *mut *mut c_char,
) -> c_int {
    clear_out_error(out_error_json);
    match ffi_guard(|| unsafe { stop_ffi(server) }) {
        Ok(()) => STATUS_OK,
        Err(error) => {
            write_error_json(out_error_json, error.status, &error.message);
            error.status
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_server_publish_event(
    server: *mut LibmcpServer,
    record_json: *const c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    clear_out_error(out_error_json);
    match ffi_guard(|| unsafe { publish_event_ffi(server, record_json) }) {
        Ok(()) => STATUS_OK,
        Err(error) => {
            write_error_json(out_error_json, error.status, &error.message);
            error.status
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_server_free(server: *mut LibmcpServer) {
    if server.is_null() {
        return;
    }
    let pointer = server;
    let gate = {
        let server_ref = unsafe { &*pointer };
        Arc::clone(&server_ref.gate)
    };
    let _ = catch_unwind(AssertUnwindSafe(|| gate.close()));
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let server_ref = unsafe { &*pointer };
        let mut guard = lock_state(server_ref);
        let state = std::mem::replace(&mut *guard, ServerState::Stopped);
        if let ServerState::Running(running) = state {
            let _ = running.stop();
        }
    }));
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let _ = gate.wait_for_zero(None);
    }));
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        drop(Box::from_raw(pointer));
    }));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libmcp_string_free(text: *mut c_char) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !text.is_null() {
            unsafe { drop(CString::from_raw(text)) };
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_guard_maps_panic_to_panic_status() {
        let result = ffi_guard::<()>(|| panic!("boom"));
        let error = result.expect_err("panic is contained");
        assert_eq!(error.status, STATUS_PANIC);
        assert_eq!(error.message, "internal panic");
    }

    #[test]
    fn error_json_matches_structured_shape() {
        let value: serde_json::Value =
            serde_json::from_str(&error_json(STATUS_CONFIG, "bad config")).expect("json");
        assert_eq!(
            value,
            json!({
                "error": {
                    "status": 2,
                    "code": "config",
                    "message": "bad config",
                }
            })
        );
    }

    #[test]
    fn string_free_accepts_null() {
        unsafe { libmcp_string_free(ptr::null_mut()) };
    }
}
