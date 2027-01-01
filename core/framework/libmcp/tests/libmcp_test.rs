use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::raw::{c_char, c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use libmcp::{
    EventReplayCallback, LibmcpServer, LibmcpServerOptions, STATUS_CONFIG, STATUS_INVALID_ARGUMENT,
    STATUS_OK, STATUS_RUNTIME, ToolExecutorCallback, libmcp_server_free, libmcp_server_new,
    libmcp_server_port, libmcp_server_publish_event, libmcp_server_start, libmcp_server_stop,
    libmcp_string_free,
};
use serde_json::{Value, json};

const PROTOCOL_VERSION: &str = "2026-07-28";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Behavior {
    Success,
    Error,
    Null,
    NonUtf8,
    Panic,
}

struct Call {
    tool_name: String,
    arguments_json: String,
    metadata_json: String,
}

struct Progress {
    started: usize,
    released: bool,
}

struct ExecutorState {
    calls: Mutex<Vec<Call>>,
    active: AtomicUsize,
    max_active: AtomicUsize,
    returned: Mutex<Vec<CString>>,
    behavior: Mutex<Behavior>,
    block: bool,
    progress: (Mutex<Progress>, Condvar),
}

impl ExecutorState {
    fn new(behavior: Behavior) -> Self {
        Self::with_blocking(behavior, false)
    }

    fn with_blocking(behavior: Behavior, block: bool) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            returned: Mutex::new(Vec::new()),
            behavior: Mutex::new(behavior),
            block,
            progress: (
                Mutex::new(Progress {
                    started: 0,
                    released: !block,
                }),
                Condvar::new(),
            ),
        }
    }

    fn set_behavior(&self, behavior: Behavior) {
        *self.behavior.lock().unwrap_or_else(|p| p.into_inner()) = behavior;
    }

    fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|call| Call {
                tool_name: call.tool_name.clone(),
                arguments_json: call.arguments_json.clone(),
                metadata_json: call.metadata_json.clone(),
            })
            .collect()
    }

    fn release(&self) {
        let (lock, cv) = &self.progress;
        let mut progress = lock.lock().unwrap_or_else(|p| p.into_inner());
        progress.released = true;
        cv.notify_all();
    }

    fn wait_started(&self, expected: usize) {
        let (lock, cv) = &self.progress;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut progress = lock.lock().unwrap_or_else(|p| p.into_inner());
        while progress.started < expected {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for executor");
            let (next, _) = cv
                .wait_timeout(progress, remaining)
                .unwrap_or_else(|p| p.into_inner());
            progress = next;
        }
    }
}

struct ActiveGuard<'a>(&'a AtomicUsize);

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

unsafe extern "C-unwind" fn test_executor(
    user_data: *mut c_void,
    tool_name: *const c_char,
    arguments_json: *const c_char,
    request_metadata_json: *const c_char,
    out_is_error: *mut c_int,
) -> *const c_char {
    let state = unsafe { &*(user_data as *const ExecutorState) };
    let active = state.active.fetch_add(1, Ordering::SeqCst) + 1;
    state.max_active.fetch_max(active, Ordering::SeqCst);
    let _active = ActiveGuard(&state.active);
    let name = unsafe { CStr::from_ptr(tool_name) }
        .to_str()
        .unwrap_or_default()
        .to_owned();
    let arguments = unsafe { CStr::from_ptr(arguments_json) }
        .to_str()
        .unwrap_or_default()
        .to_owned();
    let metadata = unsafe { CStr::from_ptr(request_metadata_json) }
        .to_str()
        .unwrap_or_default()
        .to_owned();
    let behavior = *state.behavior.lock().unwrap_or_else(|p| p.into_inner());
    state
        .calls
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(Call {
            tool_name: name.clone(),
            arguments_json: arguments.clone(),
            metadata_json: metadata.clone(),
        });
    if state.block {
        let (lock, cv) = &state.progress;
        let mut progress = lock.lock().unwrap_or_else(|p| p.into_inner());
        progress.started += 1;
        cv.notify_all();
        while !progress.released {
            let (next, _) = cv
                .wait_timeout(progress, Duration::from_millis(20))
                .unwrap_or_else(|p| p.into_inner());
            progress = next;
        }
    }
    match behavior {
        Behavior::Panic => panic!("executor panic"),
        Behavior::Null => ptr::null(),
        Behavior::NonUtf8 => {
            let text = CString::new(vec![0xff_u8]).expect("cstring");
            let pointer = text.as_ptr();
            state
                .returned
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(text);
            pointer
        }
        Behavior::Success | Behavior::Error => {
            let text = format!("{name}|{arguments}|{metadata}");
            let text = CString::new(text).expect("cstring");
            let pointer = text.as_ptr();
            state
                .returned
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(text);
            if !out_is_error.is_null() {
                let flag = if behavior == Behavior::Error { 1 } else { 0 };
                unsafe { *out_is_error = flag };
            }
            pointer
        }
    }
}

fn take_json(pointer: *mut c_char) -> Value {
    if pointer.is_null() {
        return Value::Null;
    }
    let text = unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .expect("error JSON is UTF-8")
        .to_owned();
    unsafe { libmcp_string_free(pointer) };
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("invalid JSON: {error}: {text}"))
}

fn assert_error(error: &Value, status: c_int, code: &str) {
    assert_eq!(error["error"]["status"], json!(status), "{error}");
    assert_eq!(error["error"]["code"], json!(code), "{error}");
    assert!(error["error"]["message"].is_string(), "{error}");
}

fn executor_callback() -> ToolExecutorCallback {
    Some(test_executor as unsafe extern "C-unwind" fn(_, _, _, _, _) -> _)
}

fn no_replay() -> EventReplayCallback {
    None
}

fn options_for(
    tools_json: *const c_char,
    events_json: *const c_char,
    user_data: *mut c_void,
    executor: ToolExecutorCallback,
    max_concurrent: u32,
    shutdown_ms: u32,
) -> LibmcpServerOptions {
    LibmcpServerOptions {
        bind_address: ptr::null(),
        port: 0,
        tools_json,
        tool_executor: executor,
        events_json,
        event_replay: no_replay(),
        mdns_service_type: ptr::null(),
        mdns_instance_name: ptr::null(),
        mdns_host_name: ptr::null(),
        mdns_txt_json: ptr::null(),
        user_data,
        max_concurrent_tool_calls: max_concurrent,
        shutdown_timeout_ms: shutdown_ms,
        max_request_body_bytes: 0,
        instructions: ptr::null(),
    }
}

fn new_server_with(
    tools_json: &str,
    events_json: Option<&str>,
    user_data: *mut c_void,
    executor: ToolExecutorCallback,
    max_concurrent: u32,
    shutdown_ms: u32,
) -> Result<*mut LibmcpServer, (c_int, Value)> {
    let tools = CString::new(tools_json).expect("tools cstring");
    let events = events_json.map(|value| CString::new(value).expect("events cstring"));
    let options = options_for(
        tools.as_ptr(),
        events.as_ref().map_or(ptr::null(), |value| value.as_ptr()),
        user_data,
        executor,
        max_concurrent,
        shutdown_ms,
    );
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    let error = take_json(error);
    if status == STATUS_OK {
        assert!(server.is_null() == false);
        Ok(server)
    } else {
        assert!(server.is_null());
        Err((status, error))
    }
}

fn start_server(server: *mut LibmcpServer) -> Result<u16, (c_int, Value)> {
    let mut port: u16 = 0;
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_start(server, &mut port, &mut error) };
    let error = take_json(error);
    if status == STATUS_OK {
        assert_ne!(port, 0);
        Ok(port)
    } else {
        assert_eq!(port, 0);
        Err((status, error))
    }
}

fn stop_server(server: *mut LibmcpServer) -> Result<(), (c_int, Value)> {
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_stop(server, &mut error) };
    let error = take_json(error);
    if status == STATUS_OK {
        assert!(error.is_null());
        Ok(())
    } else {
        Err((status, error))
    }
}

fn port_of(server: *const LibmcpServer) -> Result<u16, (c_int, Value)> {
    let mut port: u16 = 0;
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_port(server, &mut port, &mut error) };
    let error = take_json(error);
    if status == STATUS_OK {
        Ok(port)
    } else {
        Err((status, error))
    }
}

fn publish_event(server: *mut LibmcpServer, record: &str) -> Result<(), (c_int, Value)> {
    let record = CString::new(record).expect("record cstring");
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_publish_event(server, record.as_ptr(), &mut error) };
    let error = take_json(error);
    if status == STATUS_OK {
        Ok(())
    } else {
        Err((status, error))
    }
}


struct SseClient {
    reader: BufReader<TcpStream>,
    chunked: bool,
    pending: Vec<u8>,
}

impl SseClient {
    fn open(port: u16, body: &Value) -> Self {
        let payload = body.to_string();
        let method = body["method"].as_str().unwrap_or_default();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: {PROTOCOL_VERSION}\r\nMcp-Method: {method}\r\nContent-Length: {}\r\n\r\n{}",
            payload.len(),
            payload
        );
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect MCP server");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        stream.write_all(request.as_bytes()).expect("write stream request");
        stream.flush().expect("flush stream request");
        let mut reader = BufReader::new(stream);
        let mut status = String::new();
        reader.read_line(&mut status).expect("read status line");
        assert!(
            status.starts_with("HTTP/1.1 200"),
            "unexpected stream status: {status}"
        );
        let mut chunked = false;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).expect("read stream header");
            let trimmed = header.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if trimmed.to_ascii_lowercase().starts_with("transfer-encoding:")
                && trimmed.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
        Self {
            reader,
            chunked,
            pending: Vec::new(),
        }
    }

    fn read_more(&mut self) -> bool {
        if self.chunked {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) | Err(_) => return false,
                Ok(_) => {}
            }
            let trimmed = line.trim();
            let size_text = trimmed.split(';').next().unwrap_or_default();
            let size = match usize::from_str_radix(size_text, 16) {
                Ok(size) => size,
                Err(_) => return false,
            };
            if size == 0 {
                return false;
            }
            let mut chunk = vec![0_u8; size];
            if self.reader.read_exact(&mut chunk).is_err() {
                return false;
            }
            self.pending.extend_from_slice(&chunk);
            let mut crlf = [0_u8; 2];
            let _ = self.reader.read_exact(&mut crlf);
            true
        } else {
            let mut buffer = [0_u8; 4096];
            match self.reader.read(&mut buffer) {
                Ok(0) | Err(_) => false,
                Ok(count) => {
                    self.pending.extend_from_slice(&buffer[..count]);
                    true
                }
            }
        }
    }

    fn next_message(&mut self) -> Option<Value> {
        loop {
            if let Some(frame) = take_sse_frame(&mut self.pending) {
                let frame = String::from_utf8_lossy(&frame).into_owned();
                let mut data = String::new();
                for line in frame.lines() {
                    if let Some(rest) = line.strip_prefix("data:") {
                        if !data.is_empty() {
                            data.push('\n');
                        }
                        data.push_str(rest.trim_start());
                    }
                }
                if data.is_empty() {
                    continue;
                }
                return Some(serde_json::from_str(&data).unwrap_or_else(|error| {
                    panic!("invalid SSE JSON: {error}: {data}")
                }));
            }
            if !self.read_more() {
                return None;
            }
        }
    }

    fn expect_message(&mut self) -> Value {
        self.next_message().expect("expected SSE message")
    }
}

fn take_sse_frame(pending: &mut Vec<u8>) -> Option<Vec<u8>> {
    let mut line_start = 0;
    let mut index = 0;
    while index < pending.len() {
        if pending[index] == b'\n' {
            let mut content_end = index;
            if content_end > line_start && pending[content_end - 1] == b'\r' {
                content_end -= 1;
            }
            if content_end == line_start {
                let frame = pending[..line_start].to_vec();
                pending.drain(..=index);
                return Some(frame);
            }
            line_start = index + 1;
        }
        index += 1;
    }
    None
}

fn stream_body(id: u64, name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "events/stream",
        "params": {
            "name": name,
            "arguments": arguments,
            "_meta": metadata("stream")
        }
    })
}

fn stream_body_with_replay(
    id: u64,
    name: &str,
    arguments: Value,
    cursor: &str,
    max_age_ms: u64,
) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "events/stream",
        "params": {
            "name": name,
            "arguments": arguments,
            "cursor": cursor,
            "maxAgeMs": max_age_ms,
            "_meta": metadata("stream-replay")
        }
    })
}

fn cancel_request_status(port: u16, request_id: u64) -> u16 {
    let body = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": {"requestId": request_id},
    })
    .to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nMCP-Protocol-Version: {PROTOCOL_VERSION}\r\nMcp-Method: notifications/cancelled\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let (head, _) = raw_http(port, request.as_bytes());
    head.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0)
}

#[derive(Clone)]
enum ReplayResponse {
    Success(Value),
    Failure { status: c_int, message: String },
}

struct ReplayState {
    calls: Mutex<Vec<Value>>,
    responses: Mutex<VecDeque<ReplayResponse>>,
    returned: Mutex<Vec<CString>>,
}

impl ReplayState {
    fn new(responses: Vec<ReplayResponse>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            responses: Mutex::new(VecDeque::from(responses)),
            returned: Mutex::new(Vec::new()),
        }
    }

    fn push(&self, response: ReplayResponse) {
        self.responses
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(response);
    }

    fn calls(&self) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
}

unsafe extern "C-unwind" fn test_replay_callback(
    user_data: *mut c_void,
    request_json: *const c_char,
    out_result_json: *mut *const c_char,
    out_error_message: *mut *const c_char,
) -> c_int {
    let state = unsafe { &*(user_data as *const ReplayState) };
    let request = unsafe { CStr::from_ptr(request_json) }
        .to_str()
        .unwrap_or_default()
        .to_owned();
    let parsed: Value = serde_json::from_str(&request).unwrap_or(Value::Null);
    state
        .calls
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(parsed);
    let response = state
        .responses
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .pop_front()
        .unwrap_or(ReplayResponse::Failure {
            status: 1,
            message: "no scripted replay response".to_owned(),
        });
    unsafe {
        *out_result_json = ptr::null();
        *out_error_message = ptr::null();
    }
    match response {
        ReplayResponse::Success(value) => {
            let text = CString::new(value.to_string()).expect("result CString");
            let pointer = text.as_ptr();
            state
                .returned
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(text);
            unsafe { *out_result_json = pointer };
            0
        }
        ReplayResponse::Failure { status, message } => {
            let text = CString::new(message).expect("error CString");
            let pointer = text.as_ptr();
            state
                .returned
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(text);
            unsafe { *out_error_message = pointer };
            status
        }
    }
}

fn replay_callback() -> EventReplayCallback {
    Some(test_replay_callback as unsafe extern "C-unwind" fn(_, _, _, _) -> _)
}

fn new_server_with_replay(
    events_json: &str,
    replay: EventReplayCallback,
    user_data: *mut c_void,
    shutdown_ms: u32,
) -> *mut LibmcpServer {
    let tools = CString::new("[]").expect("tools");
    let events = CString::new(events_json).expect("events");
    let mut options = options_for(
        tools.as_ptr(),
        events.as_ptr(),
        user_data,
        None,
        0,
        shutdown_ms,
    );
    options.event_replay = replay;
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_OK, "{}", take_json(error));
    assert!(!server.is_null());
    server
}


struct BlockingReplayState {
    active: AtomicUsize,
    max_active: AtomicUsize,
    returned: Mutex<Vec<CString>>,
    progress: (Mutex<Progress>, Condvar),
}

impl BlockingReplayState {
    fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            returned: Mutex::new(Vec::new()),
            progress: (
                Mutex::new(Progress {
                    started: 0,
                    released: false,
                }),
                Condvar::new(),
            ),
        }
    }

    fn release(&self) {
        let (lock, cv) = &self.progress;
        let mut progress = lock.lock().unwrap_or_else(|p| p.into_inner());
        progress.released = true;
        cv.notify_all();
    }

    fn wait_started(&self, expected: usize) {
        let (lock, cv) = &self.progress;
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut progress = lock.lock().unwrap_or_else(|p| p.into_inner());
        while progress.started < expected {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "timed out waiting for replay callback");
            let (next, _) = cv
                .wait_timeout(progress, remaining)
                .unwrap_or_else(|p| p.into_inner());
            progress = next;
        }
    }
}

struct ReplayActiveGuard<'a>(&'a AtomicUsize);

impl Drop for ReplayActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

unsafe extern "C-unwind" fn blocking_replay_callback(
    user_data: *mut c_void,
    request_json: *const c_char,
    out_result_json: *mut *const c_char,
    out_error_message: *mut *const c_char,
) -> c_int {
    let state = unsafe { &*(user_data as *const BlockingReplayState) };
    let active = state.active.fetch_add(1, Ordering::SeqCst) + 1;
    state.max_active.fetch_max(active, Ordering::SeqCst);
    let _active = ReplayActiveGuard(&state.active);
    let _ = unsafe { CStr::from_ptr(request_json) };
    {
        let (lock, cv) = &state.progress;
        let mut progress = lock.lock().unwrap_or_else(|p| p.into_inner());
        progress.started += 1;
        cv.notify_all();
        while !progress.released {
            let (next, _) = cv
                .wait_timeout(progress, Duration::from_millis(20))
                .unwrap_or_else(|p| p.into_inner());
            progress = next;
        }
    }
    let result = CString::new(
        json!({
            "events": [],
            "status": {"cursor": null, "truncated": false, "hasMore": false}
        })
        .to_string(),
    )
    .expect("result CString");
    let pointer = result.as_ptr();
    state
        .returned
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(result);
    unsafe {
        *out_result_json = pointer;
        *out_error_message = ptr::null();
    }
    0
}

fn blocking_replay() -> EventReplayCallback {
    Some(blocking_replay_callback as unsafe extern "C-unwind" fn(_, _, _, _) -> _)
}

fn sample_events_json() -> String {
    json!([
        {
            "name": "light_changed",
            "description": "light state changed",
            "inputSchema": {"type": "object"},
            "payloadSchema": {"type": "object"}
        },
        {
            "name": "job_finished",
            "description": "job finished",
            "delivery": ["push"],
            "inputSchema": {"type": "object"}
        }
    ])
    .to_string()
}

fn raw_http(port: u16, request: &[u8]) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    stream.write_all(request).expect("write request");
    stream.flush().expect("flush request");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read response");
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response header separator");
    let head = String::from_utf8_lossy(&response[..split]).to_string();
    let body = response[split + 4..].to_vec();
    (head, body)
}

fn health(port: u16) -> (String, Vec<u8>) {
    raw_http(
        port,
        format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
}

fn metadata(session_marker: &str) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": PROTOCOL_VERSION,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": {"name": "libmcp-test", "version": "1.0"},
        "traceparent": session_marker,
    })
}

fn mcp_request(port: u16, method: &str, params: Value) -> Result<Value, String> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    })
    .to_string();
    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: {PROTOCOL_VERSION}\r\nMcp-Method: {method}\r\n"
    );
    if method == "tools/call" {
        let name = params["name"].as_str().unwrap_or_default();
        request.push_str(&format!("Mcp-Name: {name}\r\n"));
    }
    request.push_str(&format!(
        "Connection: close\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    ));
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).map_err(|e| e.to_string())?;
    if response.is_empty() {
        return Err("empty response".to_owned());
    }
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| "missing response header separator".to_owned())?;
    let head = String::from_utf8_lossy(&response[..split]);
    if !head.starts_with("HTTP/1.1 200") {
        let body = String::from_utf8_lossy(&response[split + 4..]);
        return Err(format!("unexpected HTTP response: {head}\n{body}"));
    }
    let body = String::from_utf8_lossy(&response[split + 4..]).to_string();
    serde_json::from_str(&body).map_err(|e| format!("invalid JSON response: {e}: {body}"))
}

fn mcp_call(port: u16, method: &str, params: Value) -> Value {
    mcp_request(port, method, params)
        .unwrap_or_else(|error| panic!("MCP request failed: {error}"))
}

fn tools_payload() -> String {
    json!([
        {
            "type": "function",
            "function": {
                "name": "echo",
                "description": "echoes the message argument",
                "parameters": {
                    "type": "object",
                    "properties": {"message": {"type": "string"}},
                    "required": ["message"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "fail",
                "description": "always fails",
                "parameters": {"type": "object", "properties": {}}
            }
        }
    ])
    .to_string()
}

fn call_tool(port: u16, name: &str, arguments: Value, marker: &str) -> Value {
    mcp_call(
        port,
        "tools/call",
        json!({
            "name": name,
            "arguments": arguments,
            "_meta": metadata(marker),
        }),
    )
}

#[test]
fn validation_defaults_and_malformed_arguments() {
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(ptr::null(), &mut server, &mut error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert!(server.is_null());
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    let tools = CString::new("[]").unwrap();
    let options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    let status = unsafe { libmcp_server_new(&options, ptr::null_mut(), &mut error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    let null_tools_options =
        options_for(ptr::null(), ptr::null(), ptr::null_mut(), None, 0, 0);
    let status = unsafe { libmcp_server_new(&null_tools_options, &mut server, &mut error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert!(server.is_null());
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    let bad_utf8 = b"tools\xff\0";
    let bad_utf8_options = options_for(
        bad_utf8.as_ptr().cast::<c_char>(),
        ptr::null(),
        ptr::null_mut(),
        None,
        0,
        0,
    );
    let status = unsafe { libmcp_server_new(&bad_utf8_options, &mut server, &mut error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    for malformed in [
        "not json",
        "{}",
        "[{\"type\":\"function\"}]",
        "[{\"type\":\"function\",\"function\":{\"name\":\"\"}}]",
        "[{\"type\":\"function\",\"function\":{\"name\":\"a\"}},{\"type\":\"function\",\"function\":{\"name\":\"a\"}}]",
        "[{\"type\":\"function\",\"function\":{\"name\":\"a\",\"parameters\":[]}}]",
    ] {
        let result = new_server_with(malformed, None, ptr::null_mut(), executor_callback(), 0, 0);
        let (status, error) = result.expect_err("malformed tools rejected");
        assert_eq!(status, STATUS_CONFIG, "{malformed}");
        assert_error(&error, STATUS_CONFIG, "config");
    }

    let (status, error) = new_server_with(
        &tools_payload(),
        None,
        ptr::null_mut(),
        None,
        0,
        0,
    )
    .expect_err("missing executor rejected");
    assert_eq!(status, STATUS_CONFIG);
    assert_error(&error, STATUS_CONFIG, "config");

    let server = new_server_with("[]", None, ptr::null_mut(), None, 0, 0).expect("valid server");
    let mut raw_error = ptr::null_mut();
    let status = unsafe { libmcp_server_start(server, ptr::null_mut(), &mut raw_error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(raw_error), STATUS_INVALID_ARGUMENT, "invalid_argument");
    let status = unsafe { libmcp_server_start(ptr::null_mut(), ptr::null_mut(), &mut raw_error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(raw_error), STATUS_INVALID_ARGUMENT, "invalid_argument");
    let status = unsafe { libmcp_server_port(ptr::null(), ptr::null_mut(), &mut raw_error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(raw_error), STATUS_INVALID_ARGUMENT, "invalid_argument");
    let status = unsafe { libmcp_server_stop(ptr::null_mut(), &mut raw_error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(raw_error), STATUS_INVALID_ARGUMENT, "invalid_argument");
    let status = unsafe { libmcp_server_publish_event(ptr::null_mut(), ptr::null(), &mut raw_error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(raw_error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    let port = start_server(server).expect("start after failed start arg");
    assert_ne!(port, 0);
    let accessor_port = port_of(server).expect("port accessor");
    assert_eq!(accessor_port, port);
    let response = mcp_call(port, "tools/list", json!({"_meta": metadata("list")}));
    assert_eq!(response["result"]["tools"], json!([]));
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { libmcp_server_free(ptr::null_mut()) };
    unsafe { libmcp_string_free(ptr::null_mut()) };
}

#[test]
fn lifecycle_health_readiness_and_shutdown() {
    let server = new_server_with("[]", None, ptr::null_mut(), None, 0, 0).expect("new");
    assert_eq!(port_of(server).unwrap_err().0, STATUS_RUNTIME);
    let port = start_server(server).expect("start");
    let (head, body) = health(port);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, b"{\"status\":\"ok\"}");
    let (head, _) = raw_http(
        port,
        format!("GET /other HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    );
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    let (head, _) = raw_http(
        port,
        format!("POST /other HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    );
    assert!(head.starts_with("HTTP/1.1 404"), "{head}");
    let (head, _) = raw_http(
        port,
        format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    );
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");

    let status = unsafe { libmcp_server_start(server, &mut 0, ptr::null_mut()) };
    assert_eq!(status, STATUS_RUNTIME);
    stop_server(server).expect("stop");
    stop_server(server).expect("second stop");
    let (status, error) = port_of(server).expect_err("port after stop");
    assert_eq!(status, STATUS_RUNTIME);
    assert_error(&error, STATUS_RUNTIME, "runtime");
    let mut port_out = 123;
    let mut start_error = ptr::null_mut();
    let status = unsafe { libmcp_server_start(server, &mut port_out, &mut start_error) };
    assert_eq!(status, STATUS_RUNTIME);
    assert_eq!(port_out, 0);
    assert_error(&take_json(start_error), STATUS_RUNTIME, "runtime");
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    unsafe { libmcp_server_free(server) };
}

#[test]
fn tools_list_conversion_meta_passthrough_and_result_shape() {
    let state = Arc::new(ExecutorState::new(Behavior::Success));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with(
        &tools_payload(),
        None,
        user_data,
        executor_callback(),
        0,
        0,
    )
    .expect("new");
    let port = start_server(server).expect("start");

    let list = mcp_call(port, "tools/list", json!({"_meta": metadata("list")}));
    let tools = list["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 2);
    let echo = tools.iter().find(|tool| tool["name"] == "echo").expect("echo");
    assert_eq!(echo["description"], json!("echoes the message argument"));
    assert_eq!(
        echo["inputSchema"],
        json!({
            "type": "object",
            "properties": {"message": {"type": "string"}},
            "required": ["message"]
        })
    );
    let fail = tools.iter().find(|tool| tool["name"] == "fail").expect("fail");
    assert_eq!(
        fail["inputSchema"],
        json!({"type": "object", "properties": {}})
    );

    let arguments = json!({"message": "hello"});
    let marker = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
    let response = call_tool(port, "echo", arguments.clone(), marker);
    assert_eq!(response["result"]["isError"], json!(false));
    assert!(response["result"].get("structuredContent").is_none());
    let content = response["result"]["content"].as_array().expect("content");
    assert_eq!(content.len(), 1);
    assert_eq!(content[0]["type"], json!("text"));
    let text = content[0]["text"].as_str().expect("text");
    assert!(text.starts_with("echo|"), "{text}");

    let calls = state.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].tool_name, "echo");
    assert_eq!(
        serde_json::from_str::<Value>(&calls[0].arguments_json).expect("args json"),
        arguments
    );
    assert_eq!(
        serde_json::from_str::<Value>(&calls[0].metadata_json).expect("meta json"),
        metadata(marker)
    );

    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const ExecutorState)) };
}

#[test]
fn executor_error_shapes_and_panic_containment() {
    let state = Arc::new(ExecutorState::new(Behavior::Error));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with(
        &tools_payload(),
        None,
        user_data,
        executor_callback(),
        0,
        0,
    )
    .expect("new");
    let port = start_server(server).expect("start");

    let response = call_tool(port, "fail", json!({}), "error");
    assert_eq!(response["result"]["isError"], json!(true));
    assert!(response["result"].get("structuredContent").is_none());
    assert!(response["result"]["content"][0]["text"]
        .as_str()
        .expect("text")
        .starts_with("fail|"));

    state.set_behavior(Behavior::Null);
    let response = call_tool(port, "echo", json!({"message": "x"}), "null");
    assert_eq!(response["result"]["isError"], json!(true));
    assert!(response["result"]["content"][0]["text"]
        .as_str()
        .expect("text")
        .contains("returned null"));
    assert!(response["result"].get("structuredContent").is_none());

    state.set_behavior(Behavior::NonUtf8);
    let response = call_tool(port, "echo", json!({"message": "x"}), "utf8");
    assert_eq!(response["result"]["isError"], json!(true));
    assert!(response["result"]["content"][0]["text"]
        .as_str()
        .expect("text")
        .contains("non-UTF-8"));
    assert!(response["result"].get("structuredContent").is_none());

    state.set_behavior(Behavior::Panic);
    let response = call_tool(port, "echo", json!({"message": "x"}), "panic");
    assert_eq!(response["result"]["isError"], json!(true));
    assert!(response["result"]["content"][0]["text"]
        .as_str()
        .expect("text")
        .contains("panicked"));
    assert!(response["result"].get("structuredContent").is_none());

    state.set_behavior(Behavior::Success);
    let response = call_tool(port, "echo", json!({"message": "after"}), "after");
    assert_eq!(response["result"]["isError"], json!(false));
    let (head, body) = health(port);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert_eq!(body, b"{\"status\":\"ok\"}");

    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const ExecutorState)) };
}

#[test]
fn publish_event_validates_registration_and_record() {
    let events = json!([
        {
            "name": "light_changed",
            "description": "light state changed",
            "delivery": ["push"],
            "inputSchema": {"type": "object"}
        }
    ])
    .to_string();
    let server = new_server_with("[]", Some(&events), ptr::null_mut(), None, 0, 0).expect("new");
    let record = json!({
        "eventId": "e1",
        "name": "light_changed",
        "timestamp": "2026-12-31T00:00:00.000Z",
        "data": {"light": "a"},
        "cursor": "c1"
    })
    .to_string();
    let (status, error) = publish_event(server, &record).expect_err("not running");
    assert_eq!(status, STATUS_RUNTIME);
    assert_error(&error, STATUS_RUNTIME, "runtime");

    let port = start_server(server).expect("start");
    assert_ne!(port, 0);
    publish_event(server, &record).expect("valid record");
    for invalid in [
        "not json",
        "[]",
        "{\"eventId\":\"e1\",\"name\":\"light_changed\",\"timestamp\":\"2026-12-31T00:00:00.000Z\",\"data\":{},\"extra\":1}",
        "{\"eventId\":\"e1\",\"name\":\"unknown\",\"timestamp\":\"2026-12-31T00:00:00.000Z\",\"data\":{}}",
        "{\"eventId\":\"e1\",\"name\":\"light_changed\",\"timestamp\":\"2026-12-31T00:00:00.000Z\"}",
        "{\"eventId\":\"\",\"name\":\"light_changed\",\"timestamp\":\"2026-12-31T00:00:00.000Z\",\"data\":{}}",
        "{\"eventId\":\"e1\",\"name\":\"light_changed\",\"timestamp\":\"2026-12-31T00:00:00.000Z\",\"data\":{},\"cursor\":5}",
    ] {
        let (status, error) = publish_event(server, invalid).expect_err("invalid record");
        assert_eq!(status, STATUS_INVALID_ARGUMENT, "{invalid}");
        assert_error(&error, STATUS_INVALID_ARGUMENT, "invalid_argument");
    }
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_publish_event(server, ptr::null(), &mut error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    stop_server(server).expect("stop");
    let (status, error) = publish_event(server, &record).expect_err("stopped");
    assert_eq!(status, STATUS_RUNTIME);
    assert_error(&error, STATUS_RUNTIME, "runtime");
    unsafe { libmcp_server_free(server) };
}

#[test]
fn default_concurrency_bound_serializes_tool_callbacks() {
    let state = Arc::new(ExecutorState::with_blocking(Behavior::Success, true));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with(
        &tools_payload(),
        None,
        user_data,
        executor_callback(),
        0,
        0,
    )
    .expect("new");
    let port = start_server(server).expect("start");

    let first = thread::spawn(move || call_tool(port, "echo", json!({"message": "first"}), "one"));
    state.wait_started(1);
    let second = thread::spawn(move || call_tool(port, "echo", json!({"message": "second"}), "two"));
    thread::sleep(Duration::from_millis(150));
    assert_eq!(state.calls().len(), 1);
    assert_eq!(state.max_active.load(Ordering::SeqCst), 1);
    state.release();
    let first_response = first.join().expect("first thread");
    let second_response = second.join().expect("second thread");
    assert_eq!(first_response["result"]["isError"], json!(false));
    assert_eq!(second_response["result"]["isError"], json!(false));
    assert_eq!(state.calls().len(), 2);
    assert_eq!(state.max_active.load(Ordering::SeqCst), 1);

    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const ExecutorState)) };
}

#[test]
fn bounded_shutdown_reports_timeout_while_callback_runs() {
    let state = Arc::new(ExecutorState::with_blocking(Behavior::Success, true));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with(
        &tools_payload(),
        None,
        user_data,
        executor_callback(),
        0,
        100,
    )
    .expect("new");
    let port = start_server(server).expect("start");
    let call_thread =
        thread::spawn(move || mcp_request(port, "tools/call", json!({"name": "echo", "arguments": {}, "_meta": metadata("shutdown")})));
    state.wait_started(1);
    let started = Instant::now();
    let (status, error) = stop_server(server).expect_err("shutdown times out");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(status, STATUS_RUNTIME);
    assert_error(&error, STATUS_RUNTIME, "runtime");
    assert!(error["error"]["message"]
        .as_str()
        .expect("message")
        .contains("timed out"));
    state.release();
    let _ = call_thread.join();
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const ExecutorState)) };
}

#[test]
fn free_waits_for_callbacks_and_invokes_none_afterward() {
    let state = Arc::new(ExecutorState::with_blocking(Behavior::Success, true));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with(
        &tools_payload(),
        None,
        user_data,
        executor_callback(),
        0,
        5000,
    )
    .expect("new");
    let port = start_server(server).expect("start");
    let call_thread = thread::spawn(move || {
        mcp_request(
            port,
            "tools/call",
            json!({"name": "echo", "arguments": {}, "_meta": metadata("free")}),
        )
    });
    state.wait_started(1);
    let done = Arc::new(AtomicBool::new(false));
    let free_done = Arc::clone(&done);
    let address = server as usize;
    let free_thread = thread::spawn(move || {
        unsafe { libmcp_server_free(address as *mut LibmcpServer) };
        free_done.store(true, Ordering::SeqCst);
    });
    thread::sleep(Duration::from_millis(150));
    assert!(!done.load(Ordering::SeqCst));
    assert_eq!(state.calls().len(), 1);
    state.release();
    free_thread.join().expect("free thread");
    assert!(done.load(Ordering::SeqCst));
    let _ = call_thread.join();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(state.calls().len(), 1);
    unsafe { drop(Arc::from_raw(user_data as *const ExecutorState)) };
}

#[test]
fn invalid_utf8_arguments_and_records_are_structured_errors() {
    let state = Arc::new(ExecutorState::new(Behavior::Success));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with(
        &tools_payload(),
        None,
        user_data,
        executor_callback(),
        0,
        0,
    )
    .expect("new");
    let port = start_server(server).expect("start");
    let (head, _) = health(port);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let bad_utf8 = b"bad\xff\0";
    let mut error = ptr::null_mut();
    let status = unsafe {
        libmcp_server_publish_event(
            server,
            bad_utf8.as_ptr().cast::<c_char>(),
            &mut error,
        )
    };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const ExecutorState)) };
}

#[test]
fn oversized_request_body_is_rejected() {
    let tools = CString::new("[]").expect("tools");
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.max_request_body_bytes = 2048;
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_OK);
    assert!(take_json(error).is_null());
    let port = start_server(server).expect("start");
    let body = "x".repeat(4096);
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    );
    let (head, _) = raw_http(port, request.as_bytes());
    assert!(head.starts_with("HTTP/1.1 413"), "{head}");
    let response = mcp_call(port, "tools/list", json!({"_meta": metadata("limit")}));
    assert_eq!(response["result"]["tools"], json!([]));
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
}

#[test]
fn mdns_config_validation_and_disabled_behaviour() {
    let tools = CString::new("[]").expect("tools");
    let service = CString::new("_custom-mcp._tcp.local.").expect("service");
    let instance = CString::new("Custom Instance").expect("instance");
    let host = CString::new("custom-host.local.").expect("host");

    let disabled = CString::new("").expect("empty");
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = disabled.as_ptr();
    options.mdns_instance_name = ptr::null();
    options.mdns_host_name = ptr::null();
    options.mdns_txt_json = ptr::null();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_OK);
    assert!(take_json(error).is_null());
    let port = start_server(server).expect("start with mdns disabled");
    let (head, _) = health(port);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };

    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = service.as_ptr();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_CONFIG);
    assert!(server.is_null());
    assert_error(&take_json(error), STATUS_CONFIG, "config");

    let bad_service = CString::new("custom._tcp.local.").expect("bad service");
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = bad_service.as_ptr();
    options.mdns_instance_name = instance.as_ptr();
    options.mdns_host_name = host.as_ptr();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_CONFIG);
    assert!(server.is_null());
    assert_error(&take_json(error), STATUS_CONFIG, "config");

    let bad_txt = CString::new("[1]").expect("bad txt");
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = service.as_ptr();
    options.mdns_instance_name = instance.as_ptr();
    options.mdns_host_name = host.as_ptr();
    options.mdns_txt_json = bad_txt.as_ptr();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_CONFIG);
    assert!(server.is_null());
    assert_error(&take_json(error), STATUS_CONFIG, "config");

    let bad_utf8 = b"bad\xff\0";
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = bad_utf8.as_ptr().cast::<c_char>();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_INVALID_ARGUMENT);
    assert!(server.is_null());
    assert_error(&take_json(error), STATUS_INVALID_ARGUMENT, "invalid_argument");

    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = service.as_ptr();
    options.mdns_instance_name = instance.as_ptr();
    options.mdns_host_name = host.as_ptr();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_OK);
    assert!(take_json(error).is_null());
    unsafe { libmcp_server_free(server) };
}

#[test]
fn live_mdns_advertisement_is_opt_in() {
    if std::env::var("LIBMCP_LIVE_MDNS").ok().as_deref() != Some("1") {
        return;
    }
    let service_type = "_libmcp-live._tcp.local.";
    let tools = CString::new("[]").expect("tools");
    let service = CString::new(service_type).expect("service");
    let instance = CString::new("libmcp live test").expect("instance");
    let host = CString::new("libmcp-live-test.local.").expect("host");
    let txt = CString::new("{\"path\":\"/mcp\",\"v\":\"1\"}").expect("txt");
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.mdns_service_type = service.as_ptr();
    options.mdns_instance_name = instance.as_ptr();
    options.mdns_host_name = host.as_ptr();
    options.mdns_txt_json = txt.as_ptr();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_OK);
    assert!(take_json(error).is_null());
    let port = start_server(server).expect("start with mdns enabled");
    let browser = mdns_sd::ServiceDaemon::new().expect("browser daemon");
    let receiver = browser.browse(service_type).expect("browse");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut found = false;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(remaining) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) => {
                let properties = info.get_properties();
                if info.get_port() == port
                    && info.get_fullname().ends_with(service_type)
                    && properties.len() == 2
                    && properties.get_property_val_str("path") == Some("/mcp")
                    && properties.get_property_val_str("v") == Some("1")
                {
                    found = true;
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = browser.stop_browse(service_type);
    if let Ok(shutdown) = browser.shutdown() {
        let _ = shutdown.recv_timeout(Duration::from_secs(2));
    }
    assert!(found, "advertised mDNS service was not resolved");
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
}

#[test]
fn events_capability_list_and_definition_validation() {
    for invalid in [
        "[{\"name\":\"a\",\"description\":\"d\"}]",
        "[{\"name\":\"a\",\"inputSchema\":{}}]",
        "[{\"name\":\"a\",\"description\":\"d\",\"inputSchema\":[]}]",
        "[{\"name\":\"a\",\"description\":\"d\",\"inputSchema\":{},\"extra\":1}]",
        "[{\"name\":\"a\",\"description\":\"d\",\"delivery\":\"push\",\"inputSchema\":{}}]",
        "[{\"name\":\"a\",\"description\":\"d\",\"delivery\":[\"poll\"],\"inputSchema\":{}}]",
        "[{\"name\":\"a\",\"description\":\"d\",\"inputSchema\":{}},{\"name\":\"a\",\"description\":\"e\",\"inputSchema\":{}}]",
    ] {
        let result = new_server_with("[]", Some(invalid), ptr::null_mut(), None, 0, 0);
        let (status, error) = result.expect_err("invalid events rejected");
        assert_eq!(status, STATUS_CONFIG, "{invalid}");
        assert_error(&error, STATUS_CONFIG, "config");
    }

    let events = sample_events_json();
    let server = new_server_with("[]", Some(&events), ptr::null_mut(), None, 0, 0).expect("new");
    let port = start_server(server).expect("start");

    let discover = mcp_call(port, "server/discover", json!({"_meta": metadata("discover")}));
    assert_eq!(
        discover["result"]["capabilities"]["extensions"]["io.modelcontextprotocol/events"],
        json!({"events": {"types": ["light_changed", "job_finished"]}}),
        "{discover}"
    );

    let list = mcp_call(port, "events/list", json!({"_meta": metadata("events-list")}));
    assert_eq!(
        list["result"],
        json!({
            "resultType": "complete",
            "events": [
                {
                    "name": "light_changed",
                    "description": "light state changed",
                    "delivery": ["push"],
                    "inputSchema": {"type": "object"},
                    "payloadSchema": {"type": "object"}
                },
                {
                    "name": "job_finished",
                    "description": "job finished",
                    "delivery": ["push"],
                    "inputSchema": {"type": "object"}
                }
            ]
        }),
        "{list}"
    );

    let unknown = mcp_call(
        port,
        "events/stream",
        json!({
            "name": "missing",
            "arguments": {},
            "_meta": metadata("unknown")
        }),
    );
    assert_eq!(unknown["error"]["code"], json!(-32023), "{unknown}");
    let bad_cursor = mcp_call(
        port,
        "events/stream",
        json!({
            "name": "light_changed",
            "arguments": {},
            "cursor": 5,
            "_meta": metadata("bad-cursor")
        }),
    );
    assert_eq!(bad_cursor["error"]["code"], json!(-32602), "{bad_cursor}");
    let list_bad_cursor = mcp_call(
        port,
        "events/list",
        json!({"cursor": "missing", "_meta": metadata("bad-list")}),
    );
    assert_eq!(
        list_bad_cursor["error"]["code"],
        json!(-32602),
        "{list_bad_cursor}"
    );

    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
}

#[test]
fn events_stream_live_filters_and_cancels_without_replay_callback() {
    let events = sample_events_json();
    let server = new_server_with("[]", Some(&events), ptr::null_mut(), None, 0, 0).expect("new");
    let port = start_server(server).expect("start");
    let mut stream = SseClient::open(
        port,
        &stream_body(5, "light_changed", json!({"light": "a"})),
    );
    let active = stream.expect_message();
    assert_eq!(active["method"], json!("notifications/events/active"), "{active}");
    assert_eq!(active["params"]["cursor"], json!(null));
    assert_eq!(active["params"]["truncated"], json!(false));
    assert_eq!(active["params"]["heartbeatMs"], json!(30_000));
    assert_eq!(
        active["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
        json!(5)
    );

    let nonmatching = json!({
        "eventId": "evt-other",
        "name": "light_changed",
        "timestamp": "2026-12-31T12:00:00.000Z",
        "data": {"light": "b"}
    })
    .to_string();
    publish_event(server, &nonmatching).expect("publish nonmatching");
    let matching = json!({
        "eventId": "evt-a",
        "name": "light_changed",
        "timestamp": "2026-12-31T12:00:01.000Z",
        "data": {"light": "a"},
        "cursor": "cur-a"
    })
    .to_string();
    publish_event(server, &matching).expect("publish matching");
    let event = stream.expect_message();
    assert_eq!(event["method"], json!("notifications/events/event"), "{event}");
    assert_eq!(event["params"]["eventId"], json!("evt-a"));
    assert_eq!(event["params"]["name"], json!("light_changed"));
    assert_eq!(event["params"]["timestamp"], json!("2026-12-31T12:00:01.000Z"));
    assert_eq!(event["params"]["data"], json!({"light": "a"}));
    assert_eq!(event["params"]["cursor"], json!("cur-a"));
    assert_eq!(
        event["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
        json!(5)
    );

    assert_eq!(cancel_request_status(port, 5), 202);
    let cancelled = stream.expect_message();
    assert_eq!(cancelled["error"]["code"], json!(-32800), "{cancelled}");

    let mut wildcard = SseClient::open(port, &stream_body(6, "light_changed", json!({})));
    let wildcard_active = wildcard.expect_message();
    assert_eq!(wildcard_active["method"], json!("notifications/events/active"));
    let default_cursor = json!({
        "eventId": "evt-default",
        "name": "light_changed",
        "timestamp": "2026-12-31T12:00:02.000Z",
        "data": {"other": true}
    })
    .to_string();
    publish_event(server, &default_cursor).expect("publish default cursor");
    let wildcard_event = wildcard.expect_message();
    assert_eq!(wildcard_event["params"]["eventId"], json!("evt-default"));
    assert_eq!(wildcard_event["params"]["cursor"], json!("evt-default"));
    assert_eq!(cancel_request_status(port, 6), 202);
    let wildcard_cancelled = wildcard.expect_message();
    assert_eq!(wildcard_cancelled["error"]["code"], json!(-32800));

    let (head, _) = health(port);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
}

#[test]
fn events_stream_replay_callback_paginates_and_validates_status() {
    let events = sample_events_json();
    let state = Arc::new(ReplayState::new(vec![
        ReplayResponse::Success(json!({
            "events": [{
                "eventId": "evt-1",
                "name": "job_finished",
                "timestamp": "2026-12-31T12:00:00.000Z",
                "data": {"session_id": "s1", "description": "first"},
                "cursor": "c1"
            }],
            "status": {"cursor": "c1", "truncated": true, "hasMore": true}
        })),
        ReplayResponse::Success(json!({
            "events": [{
                "eventId": "evt-2",
                "name": "job_finished",
                "timestamp": "2026-12-31T12:00:01.000Z",
                "data": {"session_id": "s1", "description": "second"},
                "cursor": "c2"
            }],
            "status": {"cursor": "c2", "truncated": false, "hasMore": false}
        })),
    ]));
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with_replay(&events, replay_callback(), user_data, 0);
    let port = start_server(server).expect("start");

    let mut stream = SseClient::open(
        port,
        &stream_body_with_replay(
            11,
            "job_finished",
            json!({"session_id": "s1"}),
            "old",
            5_000,
        ),
    );
    let active = stream.expect_message();
    assert_eq!(active["method"], json!("notifications/events/active"), "{active}");
    assert_eq!(active["params"]["cursor"], json!("c2"));
    assert_eq!(active["params"]["truncated"], json!(true));
    assert_eq!(active["params"]["heartbeatMs"], json!(30_000));
    assert_eq!(
        active["params"]["_meta"]["io.modelcontextprotocol/subscriptionId"],
        json!(11)
    );
    let first = stream.expect_message();
    assert_eq!(first["method"], json!("notifications/events/event"), "{first}");
    assert_eq!(first["params"]["eventId"], json!("evt-1"));
    assert_eq!(first["params"]["cursor"], json!("c1"));
    assert_eq!(first["params"]["data"]["session_id"], json!("s1"));
    let second = stream.expect_message();
    assert_eq!(second["params"]["eventId"], json!("evt-2"));
    assert_eq!(second["params"]["cursor"], json!("c2"));

    let calls = state.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0],
        json!({
            "name": "job_finished",
            "arguments": {"session_id": "s1"},
            "cursor": "old",
            "maxAgeMs": 5000
        })
    );
    assert_eq!(calls[1]["cursor"], json!("c1"));
    assert_eq!(cancel_request_status(port, 11), 202);
    let cancelled = stream.expect_message();
    assert_eq!(cancelled["error"]["code"], json!(-32800), "{cancelled}");

    state.push(ReplayResponse::Success(json!({
        "events": [],
        "status": {"cursor": null, "truncated": false, "hasMore": true}
    })));
    let invalid = mcp_call(
        port,
        "events/stream",
        json!({
            "name": "job_finished",
            "arguments": {"session_id": "s1"},
            "_meta": metadata("invalid-replay")
        }),
    );
    assert_eq!(invalid["error"]["code"], json!(-32603), "{invalid}");
    assert!(
        invalid["error"]["message"]
            .as_str()
            .expect("message")
            .contains("invalid event replay"),
        "{invalid}"
    );

    state.push(ReplayResponse::Failure {
        status: 1,
        message: "host replay unavailable".to_owned(),
    });
    let failed = mcp_call(
        port,
        "events/stream",
        json!({
            "name": "job_finished",
            "arguments": {"session_id": "s1"},
            "_meta": metadata("failed-replay")
        }),
    );
    assert_eq!(failed["error"]["code"], json!(-32603), "{failed}");
    assert!(
        failed["error"]["message"]
            .as_str()
            .expect("message")
            .contains("host replay unavailable"),
        "{failed}"
    );

    let (head, _) = health(port);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const ReplayState)) };
}

#[test]
fn replay_callbacks_run_concurrently_and_stop_is_bounded() {
    let events = sample_events_json();
    let state = Arc::new(BlockingReplayState::new());
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with_replay(
        &events,
        blocking_replay(),
        user_data,
        200,
    );
    let port = start_server(server).expect("start");

    let first_port = port;
    let first = thread::spawn(move || {
        SseClient::open(
            first_port,
            &stream_body(14, "job_finished", json!({"session_id": "s1"})),
        )
    });
    let second_port = port;
    let second = thread::spawn(move || {
        SseClient::open(
            second_port,
            &stream_body(15, "job_finished", json!({"session_id": "s2"})),
        )
    });
    state.wait_started(2);
    assert_eq!(state.max_active.load(Ordering::SeqCst), 2);
    state.release();
    let mut first = first.join().expect("first stream");
    let mut second = second.join().expect("second stream");
    let first_active = first.expect_message();
    let second_active = second.expect_message();
    assert_eq!(first_active["method"], json!("notifications/events/active"));
    assert_eq!(second_active["method"], json!("notifications/events/active"));
    assert_eq!(cancel_request_status(port, 14), 202);
    let first_cancelled = first.expect_message();
    assert_eq!(first_cancelled["error"]["code"], json!(-32800));
    assert_eq!(cancel_request_status(port, 15), 202);
    let second_cancelled = second.expect_message();
    assert_eq!(second_cancelled["error"]["code"], json!(-32800));
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const BlockingReplayState)) };

    let state = Arc::new(BlockingReplayState::new());
    let user_data = Arc::into_raw(Arc::clone(&state)) as *mut c_void;
    let server = new_server_with_replay(
        &events,
        blocking_replay(),
        user_data,
        150,
    );
    let port = start_server(server).expect("start");
    let stream_port = port;
    let stream = thread::spawn(move || {
        SseClient::open(
            stream_port,
            &stream_body(16, "job_finished", json!({"session_id": "s3"})),
        )
    });
    state.wait_started(1);
    let started = Instant::now();
    let (status, error) = stop_server(server).expect_err("shutdown times out");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(status, STATUS_RUNTIME);
    assert_error(&error, STATUS_RUNTIME, "runtime");
    assert!(error["error"]["message"]
        .as_str()
        .expect("message")
        .contains("timed out"));
    state.release();
    let _ = stream.join();
    unsafe { libmcp_server_free(server) };
    unsafe { drop(Arc::from_raw(user_data as *const BlockingReplayState)) };
}

#[test]
fn instructions_reach_discover_and_are_omitted_when_unset() {
    let instructions = "Scheduled jobs finish asynchronously. Register an event-trigger automation for hue.scheduled_job.finished.";
    let tools = CString::new("[]").expect("tools");
    let instructions_c = CString::new(instructions).expect("instructions");
    let mut options = options_for(tools.as_ptr(), ptr::null(), ptr::null_mut(), None, 0, 0);
    options.instructions = instructions_c.as_ptr();
    let mut server = ptr::null_mut();
    let mut error = ptr::null_mut();
    let status = unsafe { libmcp_server_new(&options, &mut server, &mut error) };
    assert_eq!(status, STATUS_OK, "{:?}", take_json(error));
    let port = start_server(server).expect("start");

    let discover = mcp_call(port, "server/discover", json!({"_meta": metadata("instructions")}));
    assert_eq!(discover["result"]["instructions"], json!(instructions), "{discover}");

    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };

    let server = new_server_with("[]", None, ptr::null_mut(), None, 0, 0).expect("new");
    let port = start_server(server).expect("start");
    let discover = mcp_call(
        port,
        "server/discover",
        json!({"_meta": metadata("no-instructions")}),
    );
    assert!(discover["result"].get("instructions").is_none(), "{discover}");
    stop_server(server).expect("stop");
    unsafe { libmcp_server_free(server) };
}
