use std::collections::BTreeMap;
use std::ffi::CStr;
use std::net::IpAddr;
use std::os::raw::c_char;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use crate::error::ApiError;
use crate::events::{EventDefinitions, parse_events_json};
use crate::ffi::{EventReplayCallback, LibmcpServerOptions};
use crate::tools::{CallbackGate, CallbackToolExecutor, ToolDefinition, parse_tools_json};

pub const DEFAULT_BIND_ADDRESS: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 0;
pub const DEFAULT_MAX_CONCURRENT_TOOL_CALLS: u32 = 1;
pub const DEFAULT_SHUTDOWN_TIMEOUT_MS: u32 = 5000;
pub const DEFAULT_MAX_REQUEST_BODY_BYTES: u64 = 1024 * 1024;

#[allow(dead_code)]
#[derive(Clone)]
pub struct MdnsConfig {
    pub service_type: String,
    pub instance_name: String,
    pub host_name: String,
    pub txt: BTreeMap<String, String>,
}

#[derive(Clone)]
pub struct ServerConfig {
    pub bind_address: IpAddr,
    pub port: u16,
    pub tools: Vec<ToolDefinition>,
    pub executor: Option<Arc<CallbackToolExecutor>>,
    pub events: EventDefinitions,
    #[allow(dead_code)]
    pub event_replay: EventReplayCallback,
    #[allow(dead_code)]
    pub mdns: Option<MdnsConfig>,
    pub max_concurrent_tool_calls: usize,
    pub shutdown_timeout: Duration,
    pub max_request_body_bytes: usize,
}

pub unsafe fn parse_options(
    options: &LibmcpServerOptions,
    gate: Arc<CallbackGate>,
) -> Result<ServerConfig, ApiError> {
    let bind_address = match unsafe { optional_utf8(options.bind_address, "options.bind_address") }? {
        Some(text) if !text.trim().is_empty() => text
            .trim()
            .parse::<IpAddr>()
            .map_err(|_| ApiError::config("options.bind_address must be a valid IP address"))?,
        _ => DEFAULT_BIND_ADDRESS
            .parse::<IpAddr>()
            .map_err(|_| ApiError::config("default bind address is invalid"))?,
    };
    let port = if options.port == 0 {
        DEFAULT_PORT
    } else {
        options.port
    };
    let tools_text = unsafe { required_utf8(options.tools_json, "options.tools_json") }?;
    let tools = parse_tools_json(&tools_text)?;
    if !tools.is_empty() && options.tool_executor.is_none() {
        return Err(ApiError::config(
            "options.tool_executor is required when tools are defined",
        ));
    }
    let executor = options.tool_executor.map(|callback| {
        Arc::new(CallbackToolExecutor::new(
            callback,
            options.user_data,
            Arc::clone(&gate),
        ))
    });
    let events_text = unsafe { optional_utf8(options.events_json, "options.events_json") }?;
    let events = parse_events_json(events_text.as_deref())?;
    let mdns = parse_mdns_options(options)?;
    let max_concurrent_tool_calls = if options.max_concurrent_tool_calls == 0 {
        DEFAULT_MAX_CONCURRENT_TOOL_CALLS
    } else {
        options.max_concurrent_tool_calls
    };
    let max_concurrent_tool_calls = usize::try_from(max_concurrent_tool_calls)
        .map_err(|_| ApiError::config("options.max_concurrent_tool_calls is out of range"))?;
    let shutdown_timeout_ms = if options.shutdown_timeout_ms == 0 {
        DEFAULT_SHUTDOWN_TIMEOUT_MS
    } else {
        options.shutdown_timeout_ms
    };
    let max_request_body_bytes = if options.max_request_body_bytes == 0 {
        DEFAULT_MAX_REQUEST_BODY_BYTES
    } else {
        options.max_request_body_bytes
    };
    let max_request_body_bytes = usize::try_from(max_request_body_bytes)
        .map_err(|_| ApiError::config("options.max_request_body_bytes is out of range"))?;
    Ok(ServerConfig {
        bind_address,
        port,
        tools,
        executor,
        events,
        event_replay: options.event_replay,
        mdns,
        max_concurrent_tool_calls,
        shutdown_timeout: Duration::from_millis(u64::from(shutdown_timeout_ms)),
        max_request_body_bytes,
    })
}

fn parse_mdns_options(options: &LibmcpServerOptions) -> Result<Option<MdnsConfig>, ApiError> {
    let service_type = unsafe { optional_utf8(options.mdns_service_type, "options.mdns_service_type") }?;
    let Some(service_type) = service_type.filter(|text| !text.trim().is_empty()) else {
        return Ok(None);
    };
    let instance_name =
        unsafe { optional_utf8(options.mdns_instance_name, "options.mdns_instance_name") }?
            .unwrap_or_default();
    let host_name =
        unsafe { optional_utf8(options.mdns_host_name, "options.mdns_host_name") }?
            .unwrap_or_default();
    let txt_json = unsafe { optional_utf8(options.mdns_txt_json, "options.mdns_txt_json") }?;
    let txt = parse_mdns_txt(txt_json.as_deref())?;
    Ok(Some(MdnsConfig {
        service_type,
        instance_name,
        host_name,
        txt,
    }))
}

fn parse_mdns_txt(txt_json: Option<&str>) -> Result<BTreeMap<String, String>, ApiError> {
    let Some(txt_json) = txt_json else {
        return Ok(BTreeMap::new());
    };
    if txt_json.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let value: Value = serde_json::from_str(txt_json)
        .map_err(|error| ApiError::config(format!("invalid mdns_txt_json: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| ApiError::config("invalid mdns_txt_json: must be an object"))?;
    let mut entries = BTreeMap::new();
    for (key, value) in object {
        let text = value.as_str().ok_or_else(|| {
            ApiError::config(format!("invalid mdns_txt_json: value for '{key}' must be a string"))
        })?;
        if key.is_empty() || key.as_bytes().contains(&0) || text.as_bytes().contains(&0) {
            return Err(ApiError::config(
                "invalid mdns_txt_json: keys and values must be non-empty and NUL-free",
            ));
        }
        entries.insert(key.clone(), text.to_owned());
    }
    Ok(entries)
}

pub unsafe fn required_utf8(
    pointer: *const c_char,
    field: &str,
) -> Result<String, ApiError> {
    if pointer.is_null() {
        return Err(ApiError::invalid_argument(format!("{field} must not be null")));
    }
    match unsafe { CStr::from_ptr(pointer) }.to_str() {
        Ok(text) => Ok(text.to_owned()),
        Err(_) => Err(ApiError::invalid_argument(format!(
            "{field} must be valid UTF-8"
        ))),
    }
}

pub unsafe fn optional_utf8(
    pointer: *const c_char,
    field: &str,
) -> Result<Option<String>, ApiError> {
    if pointer.is_null() {
        return Ok(None);
    }
    match unsafe { CStr::from_ptr(pointer) }.to_str() {
        Ok(text) => Ok(Some(text.to_owned())),
        Err(_) => Err(ApiError::invalid_argument(format!(
            "{field} must be valid UTF-8"
        ))),
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::STATUS_CONFIG;
    use std::ffi::CString;
    use std::os::raw::c_void;
    use std::ptr;

    fn sample_options(tools_json: *const c_char) -> LibmcpServerOptions {
        LibmcpServerOptions {
            bind_address: ptr::null(),
            port: 0,
            tools_json,
            tool_executor: None,
            events_json: ptr::null(),
            event_replay: None,
            mdns_service_type: ptr::null(),
            mdns_instance_name: ptr::null(),
            mdns_host_name: ptr::null(),
            mdns_txt_json: ptr::null(),
            user_data: ptr::null_mut::<c_void>(),
            max_concurrent_tool_calls: 0,
            shutdown_timeout_ms: 0,
            max_request_body_bytes: 0,
        }
    }

    #[test]
    fn defaults_are_applied_for_zero_and_null_fields() {
        let tools = CString::new("[]").expect("tools");
        let gate = Arc::new(CallbackGate::new());
        let options = sample_options(tools.as_ptr());
        let config = unsafe { parse_options(&options, gate) }.expect("parse options");
        assert_eq!(
            config.bind_address,
            DEFAULT_BIND_ADDRESS.parse::<IpAddr>().expect("addr")
        );
        assert_eq!(config.port, DEFAULT_PORT);
        assert_eq!(
            config.max_concurrent_tool_calls,
            DEFAULT_MAX_CONCURRENT_TOOL_CALLS as usize
        );
        assert_eq!(
            config.shutdown_timeout,
            Duration::from_millis(u64::from(DEFAULT_SHUTDOWN_TIMEOUT_MS))
        );
        assert_eq!(
            config.max_request_body_bytes,
            DEFAULT_MAX_REQUEST_BODY_BYTES as usize
        );
        assert!(config.mdns.is_none());
        assert!(config.tools.is_empty());
    }

    #[test]
    fn empty_service_type_disables_mdns_and_invalid_bind_is_config_error() {
        let tools = CString::new("[]").expect("tools");
        let empty = CString::new("").expect("empty");
        let gate = Arc::new(CallbackGate::new());
        let mut options = sample_options(tools.as_ptr());
        options.mdns_service_type = empty.as_ptr();
        let config = unsafe { parse_options(&options, Arc::clone(&gate)) }
            .expect("empty service type disables mdns");
        assert!(config.mdns.is_none());

        let bad_bind = CString::new("not-an-ip").expect("bind");
        let mut options = sample_options(tools.as_ptr());
        options.bind_address = bad_bind.as_ptr();
        let error = match unsafe { parse_options(&options, gate) } {
            Ok(_) => panic!("bad bind accepted"),
            Err(error) => error,
        };
        assert_eq!(error.status, STATUS_CONFIG);

        let txt = CString::new("[1]").expect("txt");
        let service = CString::new("_test._tcp.local.").expect("service");
        let mut options = sample_options(tools.as_ptr());
        options.mdns_service_type = service.as_ptr();
        options.mdns_txt_json = txt.as_ptr();
        let gate = Arc::new(CallbackGate::new());
        let error = match unsafe { parse_options(&options, gate) } {
            Ok(_) => panic!("bad txt accepted"),
            Err(error) => error,
        };
        assert_eq!(error.status, STATUS_CONFIG);
    }
}
