use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::fs;
use std::io::{IsTerminal, Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use framework_c_api::{
    LIBHARNESS_EVENT_CONTEXT_PRUNED, LIBHARNESS_EVENT_TEXT, LIBHARNESS_EVENT_TOOL_CALL_FINISHED,
    LIBHARNESS_EVENT_TOOL_CALL_STARTED, LIBHARNESS_EVENT_TURN_FINISHED, LIBHARNESS_READ_EOF,
    LIBHARNESS_READ_ERROR, LIBHARNESS_READ_LINE, LIBHARNESS_READ_SHUTDOWN,
    LIBHARNESS_STATUS_CONFIG, LIBHARNESS_STATUS_INVALID_ARGUMENT, LIBHARNESS_STATUS_OK,
    LIBHARNESS_STATUS_RUNTIME, LIBHARNESS_STREAM_STDERR, LIBHARNESS_STREAM_STDOUT,
    LibharnessAgent, LibharnessAgentOptions, LibharnessSessionIo, LibharnessSessionOptions,
    libharness_agent_free, libharness_agent_new, libharness_agent_run_turn, libharness_build_info,
    libharness_config_load, libharness_config_resolve_path, libharness_session_run,
    libharness_string_free,
};
use serde_json::{Value, json};

mod build_info {
    include!(env!("LIBHARNESS_BUILD_INFO_RS"));
}

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "framework-c-api-{label}-{}-{nanos}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug, Clone)]
struct CapturedRequest {
    head: String,
    body: Vec<u8>,
}

impl CapturedRequest {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("request body JSON")
    }
}

struct ResponseSpec {
    status: &'static str,
    content_type: Option<&'static str>,
    body: Vec<u8>,
    chunk_size: usize,
}

impl ResponseSpec {
    fn sse(events: Vec<Value>) -> Self {
        let mut body = String::new();
        for event in events {
            body.push_str(&format!("data: {event}\n\n"));
        }
        body.push_str("data: [DONE]\n\n");
        Self {
            status: "200 OK",
            content_type: Some("text/event-stream"),
            body: body.into_bytes(),
            chunk_size: 19,
        }
    }

    fn status(status: &'static str, body: Value) -> Self {
        Self {
            status,
            content_type: Some("application/json"),
            body: body.to_string().into_bytes(),
            chunk_size: 19,
        }
    }

    fn write(&self, stream: &mut TcpStream) {
        let mut head = format!(
            "HTTP/1.1 {}\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.status,
            self.body.len()
        );
        if let Some(content_type) = self.content_type {
            head.push_str(&format!("Content-Type: {content_type}\r\n"));
        }
        head.push_str("\r\n");
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        for chunk in self.body.chunks(self.chunk_size.max(1)) {
            if stream.write_all(chunk).is_err() {
                return;
            }
            let _ = stream.flush();
        }
    }
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn content_length(head: &str) -> usize {
    for line in head.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            return value.trim().parse().unwrap_or(0);
        }
    }
    0
}

fn read_request(stream: &mut TcpStream) -> CapturedRequest {
    let mut buffer = Vec::new();
    let mut temp = [0u8; 1024];
    loop {
        if let Some(position) = find_bytes(&buffer, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..position]).to_string();
            let expected = content_length(&head);
            let mut body = buffer[position + 4..].to_vec();
            while body.len() < expected {
                match stream.read(&mut temp) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => body.extend_from_slice(&temp[..read]),
                }
            }
            body.truncate(expected);
            return CapturedRequest { head, body };
        }
        match stream.read(&mut temp) {
            Ok(0) | Err(_) => {
                return CapturedRequest {
                    head: String::from_utf8_lossy(&buffer).to_string(),
                    body: Vec::new(),
                };
            }
            Ok(read) => buffer.extend_from_slice(&temp[..read]),
        }
    }
}

fn spawn_server(replies: Vec<ResponseSpec>) -> (String, Arc<Mutex<Vec<CapturedRequest>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_thread = Arc::clone(&captured);
    thread::spawn(move || {
        for reply in replies {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let request = read_request(&mut stream);
            captured_thread.lock().expect("captured lock").push(request);
            reply.write(&mut stream);
            let _ = stream.shutdown(SocketShutdown::Write);
        }
    });
    (format!("http://{address}"), captured)
}

fn text_events(content: &str, finish_reason: &str) -> Vec<Value> {
    vec![
        json!({"choices": [{"index": 0, "delta": {"content": content}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish_reason}]}),
    ]
}

fn usage_event(prompt_tokens: u64, completion_tokens: u64) -> Value {
    json!({
        "choices": [],
        "usage": {
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": prompt_tokens + completion_tokens
        }
    })
}

fn tool_call_events(calls: &[(&str, &str, &str)]) -> Vec<Value> {
    let deltas: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(index, (id, name, arguments))| {
            json!({
                "index": index,
                "id": id,
                "type": "function",
                "function": {
                    "name": name,
                    "arguments": arguments
                }
            })
        })
        .collect();
    vec![
        json!({"choices": [{"index": 0, "delta": {"tool_calls": deltas}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]}),
    ]
}

fn config_json(base_url: &str, api_token: &str) -> String {
    json!({
        "apiToken": api_token,
        "baseUrl": format!("{base_url}/v1"),
        "model": "deepseek-v4.1-flash",
        "systemPrompt": "You are a test assistant.",
        "contextWindowTokens": 100000,
        "reservedOutputTokens": 1000,
        "safetyMarginTokens": 64,
        "maxToolOutputBytes": 16384,
        "maxToolRounds": 4
    })
    .to_string()
}

fn echo_tools_json() -> String {
    json!([
        {
            "type": "function",
            "function": {
                "name": "echo",
                "description": "echoes text",
                "parameters": {
                    "type": "object",
                    "properties": {"text": {"type": "string"}},
                    "required": ["text"]
                }
            }
        }
    ])
    .to_string()
}

fn c_string(text: &str) -> CString {
    CString::new(text).expect("CString")
}

fn take_string(pointer: *mut c_char) -> String {
    assert!(!pointer.is_null(), "expected allocated string");
    let text = unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .expect("string UTF-8")
        .to_owned();
    unsafe { libharness_string_free(pointer) };
    text
}

fn take_json(pointer: *mut c_char) -> Value {
    serde_json::from_str(&take_string(pointer)).expect("JSON document")
}

fn config_load_call(
    app_dir: *const c_char,
    config_path: *const c_char,
    bootstrap: c_int,
) -> (c_int, Option<Value>, Option<Value>) {
    let mut config: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status =
        unsafe { libharness_config_load(app_dir, config_path, bootstrap, &mut config, &mut error) };
    let config_document = if config.is_null() {
        None
    } else {
        Some(take_json(config))
    };
    let error_document = if error.is_null() {
        None
    } else {
        Some(take_json(error))
    };
    (status, config_document, error_document)
}

fn config_resolve_call(
    app_dir: *const c_char,
    config_path: *const c_char,
) -> (c_int, Option<String>, Option<Value>) {
    let mut path: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe {
        libharness_config_resolve_path(app_dir, config_path, &mut path, &mut error)
    };
    let resolved = if path.is_null() {
        None
    } else {
        Some(take_string(path))
    };
    let error_document = if error.is_null() {
        None
    } else {
        Some(take_json(error))
    };
    (status, resolved, error_document)
}

struct TestState {
    events: Mutex<Vec<(c_int, Value)>>,
    tool_calls: Mutex<Vec<(String, Value)>>,
    policy_calls: Mutex<Vec<Value>>,
    last_tool_output: Mutex<Option<CString>>,
    last_deny_reason: Mutex<Option<CString>>,
}

impl TestState {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            tool_calls: Mutex::new(Vec::new()),
            policy_calls: Mutex::new(Vec::new()),
            last_tool_output: Mutex::new(None),
            last_deny_reason: Mutex::new(None),
        }
    }

    fn events_of_type(&self, event_type: c_int) -> Vec<Value> {
        self.events
            .lock()
            .expect("events lock")
            .iter()
            .filter(|(kind, _)| *kind == event_type)
            .map(|(_, payload)| payload.clone())
            .collect()
    }
}

unsafe extern "C-unwind" fn test_tool_executor(
    user_data: *mut c_void,
    tool_name: *const c_char,
    arguments_json: *const c_char,
    out_is_error: *mut c_int,
) -> *const c_char {
    let state = unsafe { &*(user_data as *const TestState) };
    let name = unsafe { CStr::from_ptr(tool_name) }
        .to_str()
        .expect("tool name")
        .to_owned();
    let arguments_text = unsafe { CStr::from_ptr(arguments_json) }
        .to_str()
        .expect("arguments")
        .to_owned();
    let arguments: Value = serde_json::from_str(&arguments_text).expect("arguments JSON");
    state
        .tool_calls
        .lock()
        .expect("tool calls lock")
        .push((name.clone(), arguments.clone()));
    let (content, is_error) = if name == "echo" {
        match arguments.get("text").and_then(Value::as_str) {
            Some(text) => (format!("echo:{text}"), false),
            None => ("echo: text must be a string".to_owned(), true),
        }
    } else {
        (format!("{name}: unknown test tool"), true)
    };
    if !out_is_error.is_null() {
        unsafe { *out_is_error = if is_error { 1 } else { 0 } };
    }
    let value = CString::new(content).expect("tool output CString");
    let pointer = value.as_ptr();
    *state.last_tool_output.lock().expect("tool output lock") = Some(value);
    pointer
}

unsafe extern "C-unwind" fn test_observer(
    user_data: *mut c_void,
    event_type: c_int,
    payload_json: *const c_char,
) {
    let state = unsafe { &*(user_data as *const TestState) };
    let payload_text = unsafe { CStr::from_ptr(payload_json) }
        .to_str()
        .expect("observer payload");
    let payload: Value = serde_json::from_str(payload_text).expect("observer payload JSON");
    state
        .events
        .lock()
        .expect("events lock")
        .push((event_type, payload));
}

unsafe extern "C-unwind" fn deny_policy(
    user_data: *mut c_void,
    tool_call_json: *const c_char,
    out_deny_reason: *mut *const c_char,
) -> c_int {
    let state = unsafe { &*(user_data as *const TestState) };
    let call_text = unsafe { CStr::from_ptr(tool_call_json) }
        .to_str()
        .expect("policy call");
    let call: Value = serde_json::from_str(call_text).expect("policy call JSON");
    state
        .policy_calls
        .lock()
        .expect("policy lock")
        .push(call);
    let reason = CString::new("blocked by policy").expect("deny reason");
    let pointer = reason.as_ptr();
    *state.last_deny_reason.lock().expect("deny lock") = Some(reason);
    if !out_deny_reason.is_null() {
        unsafe { *out_deny_reason = pointer };
    }
    1
}

fn options_with(
    config_json: *const c_char,
    tools_json: *const c_char,
) -> LibharnessAgentOptions {
    LibharnessAgentOptions {
        config_json,
        tools_json,
        tool_executor: None,
        observer: None,
        policy: None,
        user_data: ptr::null_mut(),
        initial_context: ptr::null(),
    }
}

fn expect_new_error(options: *const LibharnessAgentOptions, expected_status: c_int) -> Value {
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(options, &mut agent, &mut error) };
    assert_eq!(status, expected_status);
    assert!(agent.is_null());
    assert!(!error.is_null());
    let document = take_json(error);
    assert_eq!(document["error"]["status"], expected_status);
    assert!(document["error"]["code"].is_string());
    assert!(document["error"]["message"].is_string());
    document
}

fn run_turn_json(
    agent: *mut LibharnessAgent,
    input: &str,
) -> (c_int, Option<Value>, Option<Value>) {
    let input_c = c_string(input);
    let mut report: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status =
        unsafe { libharness_agent_run_turn(agent, input_c.as_ptr(), &mut report, &mut error) };
    let report_document = if report.is_null() {
        None
    } else {
        Some(take_json(report))
    };
    let error_document = if error.is_null() {
        None
    } else {
        Some(take_json(error))
    };
    (status, report_document, error_document)
}

#[test]
fn create_run_free_lifecycle_with_text_turn_and_null_callbacks() {
    let mut events = text_events("hello world", "stop");
    events.push(usage_event(12, 3));
    let (base_url, captured) = spawn_server(vec![ResponseSpec::sse(events)]);
    let config_text = config_json(&base_url, "secret-token");
    let tools_text = "[]".to_owned();
    let config_c = c_string(&config_text);
    let tools_c = c_string(&tools_text);
    let options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(!agent.is_null());
    assert!(error.is_null());

    let (status, report, error) = run_turn_json(agent, "hi");
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_none());
    let report = report.expect("report JSON");
    assert_eq!(report["content"], "hello world");
    assert_eq!(report["finish_reason"], "stop");
    assert_eq!(report["model_requests"], 1);
    assert_eq!(report["tool_rounds"], 0);
    assert_eq!(report["tool_calls_handled"], 0);
    assert_eq!(report["usage"]["prompt_tokens"], 12);
    assert_eq!(report["usage"]["completion_tokens"], 3);
    assert_eq!(report["usage"]["total_tokens"], 15);
    assert_eq!(report["pruning"]["omitted_turns"], 0);
    assert_eq!(report["pruning"]["omitted_tokens"], 0);

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert!(requests[0].head.starts_with("POST /v1/chat/completions HTTP/1.1"));
    assert!(requests[0].head.contains("Authorization: Bearer secret-token"));
    let session_header = requests[0]
        .head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("x-opencode-session")
                .then(|| value.trim().to_owned())
        })
        .expect("session header");
    assert!(session_header.starts_with("ses_") && session_header.len() == 36);
    assert!(session_header[4..].bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(requests[0].json()["messages"][1]["content"], "hi");
    drop(requests);

    unsafe { libharness_agent_free(agent) };
    unsafe { libharness_agent_free(ptr::null_mut()) };
    unsafe { libharness_string_free(ptr::null_mut()) };
}

#[test]
fn tool_roundtrip_callback_and_observer_text_tool_context_events() {
    let mut first_events = vec![json!({
        "choices": [{"index": 0, "delta": {"content": "calling"}}]
    })];
    first_events.extend(tool_call_events(&[("call_1", "echo", "{\"text\":\"Ada\"}")]));
    first_events.push(usage_event(10, 2));
    let mut second_events = text_events("done", "stop");
    second_events.push(usage_event(20, 4));
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let state = Box::new(TestState::new());
    let user_data = (&*state as *const TestState).cast_mut().cast::<c_void>();
    let config_text = config_json(&base_url, "secret-token");
    let tools_text = echo_tools_json();
    let config_c = c_string(&config_text);
    let tools_c = c_string(&tools_text);
    let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(test_tool_executor);
    options.observer = Some(test_observer);
    options.user_data = user_data;
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(!agent.is_null());
    assert!(error.is_null());

    let (status, report, error) = run_turn_json(agent, "greet Ada");
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_none());
    let report = report.expect("report JSON");
    assert_eq!(report["content"], "done");
    assert_eq!(report["model_requests"], 2);
    assert_eq!(report["tool_rounds"], 1);
    assert_eq!(report["tool_calls_handled"], 1);

    let tool_calls = state.tool_calls.lock().expect("tool calls lock");
    assert_eq!(tool_calls.len(), 1);
    assert_eq!(tool_calls[0].0, "echo");
    assert_eq!(tool_calls[0].1, json!({"text": "Ada"}));
    drop(tool_calls);

    let event_sequence: Vec<c_int> = state
        .events
        .lock()
        .expect("events lock")
        .iter()
        .map(|(kind, _)| *kind)
        .collect();
    assert_eq!(
        event_sequence,
        vec![
            LIBHARNESS_EVENT_CONTEXT_PRUNED,
            LIBHARNESS_EVENT_TEXT,
            LIBHARNESS_EVENT_TURN_FINISHED,
            LIBHARNESS_EVENT_TOOL_CALL_STARTED,
            LIBHARNESS_EVENT_TOOL_CALL_FINISHED,
            LIBHARNESS_EVENT_CONTEXT_PRUNED,
            LIBHARNESS_EVENT_TEXT,
            LIBHARNESS_EVENT_TURN_FINISHED,
        ]
    );
    let text_events = state.events_of_type(LIBHARNESS_EVENT_TEXT);
    assert_eq!(text_events[0]["delta"], "calling");
    assert_eq!(text_events[1]["delta"], "done");
    let started = &state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_STARTED)[0];
    assert_eq!(started["index"], 0);
    assert_eq!(started["id"], "call_1");
    assert_eq!(started["name"], "echo");
    assert_eq!(started["arguments"], "{\"text\":\"Ada\"}");
    let finished = &state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_FINISHED)[0];
    assert_eq!(finished["id"], "call_1");
    assert_eq!(finished["content"], "echo:Ada");
    assert_eq!(finished["is_error"], false);
    let pruned = state.events_of_type(LIBHARNESS_EVENT_CONTEXT_PRUNED);
    assert_eq!(pruned[0]["omitted_turns"], 0);
    assert_eq!(pruned[0]["omitted_tokens"], 0);
    assert_eq!(pruned[1]["omitted_turns"], 0);
    assert_eq!(pruned[1]["omitted_tokens"], 0);
    let turns = state.events_of_type(LIBHARNESS_EVENT_TURN_FINISHED);
    assert_eq!(turns[0]["finish_reason"], "tool_calls");
    assert_eq!(turns[1]["finish_reason"], "stop");

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    let roles: Vec<&str> = second_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["system", "user", "assistant", "tool"]);
    assert_eq!(second_messages[3]["tool_call_id"], "call_1");
    assert_eq!(second_messages[3]["content"], "echo:Ada");
    drop(requests);

    unsafe { libharness_agent_free(agent) };
}

#[test]
fn tool_argument_errors_continue_turn_and_report_error_results() {
    let calls = [
        ("call_wrong", "echo", "{\"text\":5}"),
        ("call_bad", "echo", "{not json"),
        ("call_empty", "echo", "{}"),
    ];
    let first_events = tool_call_events(&calls);
    let second_events = text_events("recovered", "stop");
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let state = Box::new(TestState::new());
    let user_data = (&*state as *const TestState).cast_mut().cast::<c_void>();
    let config_text = config_json(&base_url, "secret-token");
    let tools_text = echo_tools_json();
    let config_c = c_string(&config_text);
    let tools_c = c_string(&tools_text);
    let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(test_tool_executor);
    options.observer = Some(test_observer);
    options.user_data = user_data;
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(!agent.is_null());
    assert!(error.is_null());

    let (status, report, error) = run_turn_json(agent, "run both");
    assert_eq!(status, LIBHARNESS_STATUS_OK, "error: {error:?}");
    assert!(error.is_none());
    let report = report.expect("report JSON");
    assert_eq!(report["content"], "recovered");
    assert_eq!(report["tool_rounds"], 1);
    assert_eq!(report["tool_calls_handled"], 3);

    let tool_calls = state.tool_calls.lock().expect("tool calls lock");
    assert_eq!(tool_calls.len(), 2);
    assert_eq!(tool_calls[0].0, "echo");
    assert_eq!(tool_calls[0].1, json!({"text": 5}));
    assert_eq!(tool_calls[1].0, "echo");
    assert_eq!(tool_calls[1].1, json!({}));
    drop(tool_calls);

    let finished = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_FINISHED);
    assert_eq!(finished.len(), 3);
    let finished_contents: Vec<&str> = finished
        .iter()
        .map(|event| {
            assert_eq!(event["is_error"], true);
            event["content"].as_str().expect("content")
        })
        .collect();
    assert_eq!(
        finished_contents
            .iter()
            .filter(|content| content.contains("text must be a string"))
            .count(),
        2
    );
    assert_eq!(
        finished_contents
            .iter()
            .filter(|content| content.contains("invalid JSON arguments"))
            .count(),
        1
    );

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    let tool_messages: Vec<&Value> = second_messages
        .iter()
        .filter(|message| message["role"] == "tool")
        .collect();
    assert_eq!(tool_messages.len(), 3);
    let tool_contents: Vec<&str> = tool_messages
        .iter()
        .map(|message| message["content"].as_str().expect("content"))
        .collect();
    assert_eq!(
        tool_contents
            .iter()
            .filter(|content| content.contains("text must be a string"))
            .count(),
        2
    );
    assert_eq!(
        tool_contents
            .iter()
            .filter(|content| content.contains("invalid JSON arguments"))
            .count(),
        1
    );
    let assistant_call = second_messages
        .iter()
        .find(|message| message["role"] == "assistant" && message.get("tool_calls").is_some())
        .expect("assistant tool calls");
    assert_eq!(
        assistant_call["tool_calls"][1]["function"]["arguments"],
        "{}"
    );
    drop(requests);

    unsafe { libharness_agent_free(agent) };
}

#[test]
fn deny_policy_callback_blocks_tool_execution() {
    let first_events = tool_call_events(&[("call_1", "echo", "{\"text\":\"Ada\"}")]);
    let second_events = text_events("denied handled", "stop");
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let state = Box::new(TestState::new());
    let user_data = (&*state as *const TestState).cast_mut().cast::<c_void>();
    let config_text = config_json(&base_url, "secret-token");
    let tools_text = echo_tools_json();
    let config_c = c_string(&config_text);
    let tools_c = c_string(&tools_text);
    let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(test_tool_executor);
    options.observer = Some(test_observer);
    options.policy = Some(deny_policy);
    options.user_data = user_data;
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(!agent.is_null());
    assert!(error.is_null());

    let (status, report, error) = run_turn_json(agent, "try echo");
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_none());
    let report = report.expect("report JSON");
    assert_eq!(report["content"], "denied handled");
    assert_eq!(report["tool_calls_handled"], 1);

    assert!(state.tool_calls.lock().expect("tool calls lock").is_empty());
    let policy_calls = state.policy_calls.lock().expect("policy lock");
    assert_eq!(policy_calls.len(), 1);
    assert_eq!(policy_calls[0]["index"], 0);
    assert_eq!(policy_calls[0]["id"], "call_1");
    assert_eq!(policy_calls[0]["name"], "echo");
    assert_eq!(policy_calls[0]["arguments"], "{\"text\":\"Ada\"}");
    drop(policy_calls);

    let started = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_STARTED);
    assert_eq!(started.len(), 1);
    let finished = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_FINISHED);
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0]["content"], "tool call denied: blocked by policy");
    assert_eq!(finished[0]["is_error"], true);

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    let tool_message = second_messages
        .iter()
        .find(|message| message["role"] == "tool")
        .expect("tool message");
    assert_eq!(tool_message["content"], "tool call denied: blocked by policy");
    drop(requests);

    unsafe { libharness_agent_free(agent) };
}

#[test]
fn malformed_config_tools_and_null_arguments_return_structured_errors() {
    let valid_config_text = config_json("http://127.0.0.1:1", "secret-token");
    let valid_config = c_string(&valid_config_text);
    let empty_tools = c_string("[]");
    let echo_tools = c_string(&echo_tools_json());

    expect_new_error(ptr::null(), LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let null_config_options = options_with(ptr::null(), empty_tools.as_ptr());
    expect_new_error(&null_config_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let null_tools_options = options_with(valid_config.as_ptr(), ptr::null());
    expect_new_error(&null_tools_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let cases = [
        ("{", "[]", LIBHARNESS_STATUS_CONFIG),
        (
            "{\"baseUrl\":\"http://127.0.0.1:1/v1\",\"unknownField\":1}",
            "[]",
            LIBHARNESS_STATUS_CONFIG,
        ),
        ("{\"baseUrl\":\"not-a-url\"}", "[]", LIBHARNESS_STATUS_CONFIG),
        (&valid_config_text, "{bad", LIBHARNESS_STATUS_INVALID_ARGUMENT),
        (&valid_config_text, "{}", LIBHARNESS_STATUS_INVALID_ARGUMENT),
        (
            &valid_config_text,
            "[{\"type\":\"function\"}]",
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
        ),
        (
            &valid_config_text,
            "[{\"type\":\"function\",\"function\":{\"name\":\"\"}}]",
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
        ),
        (
            &valid_config_text,
            "[{\"type\":\"function\",\"function\":{\"name\":\"a\",\"parameters\":[]}}]",
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
        ),
        (
            &valid_config_text,
            "[{\"type\":\"function\",\"function\":{\"name\":\"a\"}},{\"type\":\"function\",\"function\":{\"name\":\"a\"}}]",
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
        ),
        (
            &valid_config_text,
            "[{\"type\":\"function\",\"function\":{\"name\":\"a\\u0000b\"}}]",
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
        ),
    ];
    for (config_value, tools_value, expected_status) in cases {
        let config_c = c_string(config_value);
        let tools_c = c_string(tools_value);
        let options = options_with(config_c.as_ptr(), tools_c.as_ptr());
        expect_new_error(&options, expected_status);
    }

    let mut options = options_with(valid_config.as_ptr(), echo_tools.as_ptr());
    options.tool_executor = None;
    expect_new_error(&options, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options_with(valid_config.as_ptr(), empty_tools.as_ptr()), ptr::null_mut(), &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(!error.is_null());
    assert_eq!(
        take_json(error)["error"]["code"],
        Value::String("invalid_argument".to_owned())
    );

    let valid_options = options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    let status = unsafe { libharness_agent_new(&valid_options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(!agent.is_null());

    let input = c_string("hi");
    let mut report: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status =
        unsafe { libharness_agent_run_turn(ptr::null_mut(), input.as_ptr(), &mut report, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(report.is_null());
    assert!(!error.is_null());
    take_json(error);

    let mut report: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe {
        libharness_agent_run_turn(agent, ptr::null(), &mut report, &mut error)
    };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(report.is_null());
    assert!(!error.is_null());
    take_json(error);

    let status =
        unsafe { libharness_agent_run_turn(agent, input.as_ptr(), ptr::null_mut(), &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(!error.is_null());
    take_json(error);

    unsafe { libharness_agent_free(agent) };
}

#[test]
fn secret_values_are_redacted_from_error_json() {
    let secret = "super-secret-token";
    let config_text = json!({
        "baseUrl": "not-a-url",
        "apiToken": secret
    })
    .to_string();
    let tools_text = "[]";
    let config_c = c_string(&config_text);
    let tools_c = c_string(tools_text);
    let options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    let config_error = expect_new_error(&options, LIBHARNESS_STATUS_CONFIG);
    let rendered = config_error.to_string();
    assert!(!rendered.contains(secret));
    assert!(config_error["error"]["message"].is_string());

    let tools_config_text = config_json("http://127.0.0.1:1", secret);
    let tools_config = c_string(&tools_config_text);
    let bad_tools_text = format!(
        "[{{\"type\":\"function\",\"{secret}\":1,\"function\":{{\"name\":\"a\"}}}}]"
    );
    let bad_tools = c_string(&bad_tools_text);
    let bad_tools_options = options_with(tools_config.as_ptr(), bad_tools.as_ptr());
    let tools_error = expect_new_error(&bad_tools_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(!tools_error.to_string().contains(secret));

    let (base_url, captured) = spawn_server(vec![ResponseSpec::status(
        "401 Unauthorized",
        json!({"error": format!("bad token {secret}")}),
    )]);
    let valid_config_text = config_json(&base_url, secret);
    let valid_config = c_string(&valid_config_text);
    let empty_tools = c_string(tools_text);
    let valid_options = options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&valid_options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_null());

    let (status, report, error) = run_turn_json(agent, "hi");
    assert_eq!(status, LIBHARNESS_STATUS_RUNTIME);
    assert!(report.is_none());
    let error = error.expect("error JSON");
    let rendered = error.to_string();
    assert!(!rendered.contains(secret));
    assert_eq!(error["error"]["status"], LIBHARNESS_STATUS_RUNTIME);
    assert_eq!(error["error"]["code"], "runtime");
    assert!(
        error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("401")
    );
    assert_eq!(captured.lock().expect("captured lock").len(), 1);

    unsafe { libharness_agent_free(agent) };
}

#[test]
fn config_load_reads_explicit_path_and_returns_common_config_json() {
    let temp = TempDir::new("config-load");
    let path = temp.path().join("custom.json");
    fs::write(
        &path,
        r#"{"baseUrl":"https://example.com/v1","apiToken":"secret-token","model":"custom-model","systemPrompt":"be brief","contextWindowTokens":65536,"reservedOutputTokens":1024,"safetyMarginTokens":32,"maxToolOutputBytes":4096,"maxToolRounds":4}"#,
    )
    .expect("write config");
    let app_dir = c_string("hue-lights");
    let config_path = c_string(path.to_str().expect("path utf8"));
    for bootstrap in [0, 1] {
        let (status, config, error) =
            config_load_call(app_dir.as_ptr(), config_path.as_ptr(), bootstrap);
        assert_eq!(status, LIBHARNESS_STATUS_OK, "bootstrap {bootstrap}");
        assert!(error.is_none());
        assert_eq!(
            config.expect("config JSON"),
            json!({
                "apiToken": "secret-token",
                "baseUrl": "https://example.com/v1",
                "model": "custom-model",
                "systemPrompt": "be brief",
                "contextWindowTokens": 65536,
                "reservedOutputTokens": 1024,
                "safetyMarginTokens": 32,
                "maxToolOutputBytes": 4096,
                "maxToolRounds": 4,
                "textColor": "#ffffff",
                "thinkingTextColor": "#b0b0b0",
                "toolCallColor": "#ffffff",
                "agentResponseColor": "#ffffff",
                "notificationColor": "#ffffff"
            })
        );
    }
}

#[test]
fn config_load_applies_defaults_and_rejects_malformed_or_invalid_config() {
    let temp = TempDir::new("config-errors");
    let minimal = temp.path().join("minimal.json");
    fs::write(&minimal, r#"{"baseUrl":"https://example.com/v1"}"#).expect("write minimal");
    let app_dir = c_string("hue-lights");
    let minimal_c = c_string(minimal.to_str().expect("path utf8"));
    let (status, config, error) = config_load_call(app_dir.as_ptr(), minimal_c.as_ptr(), 0);
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_none());
    let document = config.expect("config JSON");
    assert_eq!(document["apiToken"], "");
    assert_eq!(document["model"], "minicpm5-2b");
    assert_eq!(document["systemPrompt"], "");
    assert_eq!(document["contextWindowTokens"], 131072);
    assert_eq!(document["reservedOutputTokens"], 8192);
    assert_eq!(document["safetyMarginTokens"], 64);
    assert_eq!(document["maxToolOutputBytes"], 16384);
    assert_eq!(document["maxToolRounds"], 16);
    assert_eq!(document["textColor"], "#ffffff");
    assert_eq!(document["thinkingTextColor"], "#b0b0b0");
    assert_eq!(document["toolCallColor"], "#ffffff");
    assert_eq!(document["agentResponseColor"], "#ffffff");
    assert_eq!(document["notificationColor"], "#ffffff");

    let malformed = temp.path().join("malformed.json");
    fs::write(&malformed, "{not json").expect("write malformed");
    let malformed_c = c_string(malformed.to_str().expect("path utf8"));
    let (status, config, error) = config_load_call(app_dir.as_ptr(), malformed_c.as_ptr(), 1);
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(config.is_none());
    let error = error.expect("error JSON");
    assert_eq!(error["error"]["status"], LIBHARNESS_STATUS_CONFIG);
    assert_eq!(error["error"]["code"], "config");
    assert!(
        error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("invalid config")
    );

    let secret = "config-secret-token";
    let invalid = temp.path().join("invalid.json");
    fs::write(
        &invalid,
        json!({"baseUrl": "not-a-url", "apiToken": secret}).to_string(),
    )
    .expect("write invalid");
    let invalid_c = c_string(invalid.to_str().expect("path utf8"));
    let (status, config, error) = config_load_call(app_dir.as_ptr(), invalid_c.as_ptr(), 1);
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(config.is_none());
    let error = error.expect("error JSON");
    assert_eq!(error["error"]["status"], LIBHARNESS_STATUS_CONFIG);
    assert!(!error.to_string().contains(secret));
    assert_eq!(
        fs::read_to_string(&malformed).expect("malformed unchanged"),
        "{not json"
    );
}

#[test]
fn config_load_missing_file_fails_on_non_tty_without_writing() {
    assert!(!std::io::stdin().is_terminal(), "tests expect non-TTY stdin");
    let temp = TempDir::new("config-missing");
    let missing = temp.path().join("nested").join("config.json");
    let missing_c = c_string(missing.to_str().expect("path utf8"));
    let app_dir = c_string("hue-lights");

    let (status, config, error) = config_load_call(app_dir.as_ptr(), missing_c.as_ptr(), 0);
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(config.is_none());
    let error = error.expect("error JSON");
    assert!(
        error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("read config")
    );
    assert!(!missing.exists());

    let (status, config, error) = config_load_call(app_dir.as_ptr(), missing_c.as_ptr(), 1);
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(config.is_none());
    let error = error.expect("error JSON");
    let message = error["error"]["message"].as_str().expect("message");
    assert!(message.contains("does not exist"));
    assert!(message.contains("not a terminal"));
    assert!(!missing.exists());
    assert!(!missing.parent().expect("parent").exists());
}

#[test]
fn config_load_rejects_null_and_empty_arguments() {
    let temp = TempDir::new("config-args");
    let valid_path = temp.path().join("config.json");
    fs::write(&valid_path, r#"{"baseUrl":"https://example.com/v1"}"#).expect("write");
    let valid_path_c = c_string(valid_path.to_str().expect("path utf8"));
    let app_dir = c_string("hue-lights");

    let mut config: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe {
        libharness_config_load(ptr::null(), valid_path_c.as_ptr(), 0, &mut config, &mut error)
    };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(config.is_null());
    let document = take_json(error);
    assert_eq!(document["error"]["code"], "invalid_argument");

    let empty_app = c_string("");
    let mut config: *mut c_char = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe {
        libharness_config_load(
            empty_app.as_ptr(),
            valid_path_c.as_ptr(),
            0,
            &mut config,
            &mut error,
        )
    };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(config.is_null());
    take_json(error);

    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe {
        libharness_config_load(
            app_dir.as_ptr(),
            valid_path_c.as_ptr(),
            0,
            ptr::null_mut(),
            &mut error,
        )
    };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    let document = take_json(error);
    assert_eq!(document["error"]["code"], "invalid_argument");
    assert_eq!(document["error"]["message"], "out_config_json must not be null");

    let empty_path = c_string("");
    let (status, config, error) = config_load_call(app_dir.as_ptr(), empty_path.as_ptr(), 1);
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(config.is_none());
    let error = error.expect("error JSON");
    assert!(
        error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("override")
    );
}

#[test]
fn build_info_returns_generated_version_and_commit() {
    let pointer = libharness_build_info();
    assert!(!pointer.is_null());
    let document = take_json(pointer);
    assert_eq!(document["version"], build_info::VERSION);
    assert_eq!(document["commit"], build_info::COMMIT);
    let version = document["version"].as_str().expect("version string");
    let commit = document["commit"].as_str().expect("commit string");
    assert!(!version.is_empty());
    assert_eq!(commit.len(), 40);
    assert!(
        commit
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    if version == "0.0.0" {
        assert_eq!(commit, "0000000000000000000000000000000000000000");
    }
}


#[test]
fn config_resolve_path_returns_explicit_override_without_touching_filesystem() {
    let temp = TempDir::new("config-resolve-override");
    let override_path = format!(
        "{}/missing/../custom.json",
        temp.path().to_str().expect("temp path utf8")
    );
    assert!(!Path::new(&override_path).exists());
    let app = c_string("hue-lights");
    let config_path = c_string(&override_path);
    let (status, path, error) = config_resolve_call(app.as_ptr(), config_path.as_ptr());
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_none());
    assert_eq!(path.as_deref(), Some(override_path.as_str()));
}

fn resolver_env_child_output(app_dir: &str, xdg: Option<&str>, home: Option<&str>) -> Value {
    let executable = std::env::current_exe().expect("current test executable");
    let mut command = Command::new(executable);
    command.args([
        "--exact",
        "config_resolve_path_env_child_helper",
        "--ignored",
        "--nocapture",
    ]);
    command.env("LIBHARNESS_RESOLVER_CHILD_APP", app_dir);
    command.env_remove("XDG_CONFIG_HOME");
    command.env_remove("HOME");
    if let Some(xdg) = xdg {
        command.env("XDG_CONFIG_HOME", xdg);
    }
    if let Some(home) = home {
        command.env("HOME", home);
    }
    let output = command.output().expect("run resolver child");
    assert!(
        output.status.success(),
        "status {:?} stdout {} stderr {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("child stdout utf8");
    let line = stdout
        .lines()
        .find_map(|line| line.strip_prefix("LIBHARNESS_RESOLVER_RESULT "))
        .expect("resolver child result line");
    serde_json::from_str(line).expect("resolver child result JSON")
}

#[test]
#[ignore]
fn config_resolve_path_env_child_helper() {
    let app_text =
        std::env::var("LIBHARNESS_RESOLVER_CHILD_APP").expect("resolver child app env");
    let app = c_string(&app_text);
    let (status, path, error) = config_resolve_call(app.as_ptr(), ptr::null());
    let mut result = json!({"status": status});
    if let Some(path) = path {
        result["path"] = Value::String(path);
    }
    if let Some(error) = error {
        result["error"] = error;
    }
    println!("LIBHARNESS_RESOLVER_RESULT {result}");
}

#[test]
fn config_resolve_path_uses_xdg_home_and_reports_missing_environment() {
    let xdg_result = resolver_env_child_output(
        "hue-lights",
        Some("/tmp/xdg-root"),
        Some("/tmp/home-root"),
    );
    assert_eq!(xdg_result["status"], LIBHARNESS_STATUS_OK);
    assert_eq!(xdg_result["path"], "/tmp/xdg-root/hue-lights/config.json");
    assert!(xdg_result.get("error").is_none());

    let home_result =
        resolver_env_child_output("hue-lights", None, Some("/tmp/home-root"));
    assert_eq!(home_result["status"], LIBHARNESS_STATUS_OK);
    assert_eq!(
        home_result["path"],
        "/tmp/home-root/.config/hue-lights/config.json"
    );
    assert!(home_result.get("error").is_none());

    let empty_xdg_result = resolver_env_child_output(
        "hue-lights",
        Some(""),
        Some("/tmp/home-root"),
    );
    assert_eq!(empty_xdg_result["status"], LIBHARNESS_STATUS_OK);
    assert_eq!(
        empty_xdg_result["path"],
        "/tmp/home-root/.config/hue-lights/config.json"
    );
    assert!(empty_xdg_result.get("error").is_none());

    let missing_env_result = resolver_env_child_output("hue-lights", None, None);
    assert_eq!(missing_env_result["status"], LIBHARNESS_STATUS_CONFIG);
    assert!(missing_env_result.get("path").is_none());
    let error = &missing_env_result["error"];
    assert_eq!(error["error"]["status"], LIBHARNESS_STATUS_CONFIG);
    assert_eq!(error["error"]["code"], "config");
    assert!(
        error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("set XDG_CONFIG_HOME or HOME")
    );
}

#[test]
fn config_resolve_path_rejects_invalid_arguments_and_empty_override() {
    let app = c_string("hue-lights");
    let empty_app = c_string("");
    let empty_override = c_string("");

    let (status, path, error) = config_resolve_call(ptr::null(), ptr::null());
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(path.is_none());
    let error = error.expect("resolver error JSON");
    assert_eq!(error["error"]["code"], "invalid_argument");
    assert_eq!(error["error"]["message"], "app_dir must not be null");

    let (status, path, error) = config_resolve_call(empty_app.as_ptr(), ptr::null());
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(path.is_none());
    let error = error.expect("resolver error JSON");
    assert_eq!(error["error"]["code"], "invalid_argument");
    assert_eq!(error["error"]["message"], "app_dir must not be empty");

    let (status, path, error) = config_resolve_call(app.as_ptr(), empty_override.as_ptr());
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(path.is_none());
    let error = error.expect("resolver error JSON");
    assert_eq!(error["error"]["code"], "config");
    assert!(
        error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("override")
    );

    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe {
        libharness_config_resolve_path(
            app.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            &mut error,
        )
    };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    let error = take_json(error);
    assert_eq!(error["error"]["code"], "invalid_argument");
    assert_eq!(error["error"]["message"], "out_path must not be null");
}

#[test]
fn initial_context_is_sent_after_system_prompt_before_history() {
    let (base_url, captured) = spawn_server(vec![ResponseSpec::sse(text_events("hello", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let tools_text = "[]";
    let config_c = c_string(&config_text);
    let tools_c = c_string(tools_text);
    let initial_c = c_string("startup snapshot");
    let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.initial_context = initial_c.as_ptr();
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(!agent.is_null());
    assert!(error.is_null());

    let (status, report, error) = run_turn_json(agent, "hi");
    assert_eq!(status, LIBHARNESS_STATUS_OK);
    assert!(error.is_none());
    assert_eq!(report.expect("report JSON")["content"], "hello");
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "You are a test assistant.");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], "startup snapshot");
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"], "hi");
    drop(requests);

    unsafe { libharness_agent_free(agent) };
}

#[test]
fn initial_context_null_or_empty_is_ignored() {
    for initial in [None, Some("")] {
        let (base_url, captured) =
            spawn_server(vec![ResponseSpec::sse(text_events("hello", "stop"))]);
        let config_text = config_json(&base_url, "secret-token");
        let tools_text = "[]";
        let config_c = c_string(&config_text);
        let tools_c = c_string(tools_text);
        let initial_c = initial.map(c_string);
        let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
        if let Some(initial_c) = &initial_c {
            options.initial_context = initial_c.as_ptr();
        }
        let mut agent: *mut LibharnessAgent = ptr::null_mut();
        let mut error: *mut c_char = ptr::null_mut();
        let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
        assert_eq!(status, LIBHARNESS_STATUS_OK);
        assert!(!agent.is_null());
        assert!(error.is_null());

        let (status, report, error) = run_turn_json(agent, "hi");
        assert_eq!(status, LIBHARNESS_STATUS_OK);
        assert!(error.is_none());
        assert_eq!(report.expect("report JSON")["content"], "hello");
        let requests = captured.lock().expect("captured lock");
        let messages = requests[0].json()["messages"]
            .as_array()
            .expect("messages")
            .clone();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "system");
        assert_eq!(messages[1]["role"], "user");
        assert_eq!(messages[1]["content"], "hi");
        drop(requests);

        unsafe { libharness_agent_free(agent) };
    }
}

#[test]
fn initial_context_malformed_utf8_is_rejected_without_secret_leakage() {
    let secret = "super-secret-token";
    let config_text = config_json("http://127.0.0.1:1", secret);
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let invalid = CString::new(vec![0xffu8]).expect("invalid utf8 CString");
    let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.initial_context = invalid.as_ptr();
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(agent.is_null());
    let document = take_json(error);
    assert_eq!(document["error"]["code"], "invalid_argument");
    assert!(
        document["error"]["message"]
            .as_str()
            .expect("message")
            .contains("options.initial_context")
    );
    assert!(!document.to_string().contains(secret));
}

#[test]
fn initial_context_overflow_fails_creation_before_any_turn() {
    let secret = "super-secret-token";
    let config_text = json!({
        "apiToken": secret,
        "baseUrl": "http://127.0.0.1:1/v1",
        "model": "test-model",
        "contextWindowTokens": 200,
        "reservedOutputTokens": 20,
        "safetyMarginTokens": 1,
        "maxToolOutputBytes": 16384,
        "maxToolRounds": 4
    })
    .to_string();
    let initial_text = "x".repeat(1000);
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let initial_c = c_string(&initial_text);
    let mut options = options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.initial_context = initial_c.as_ptr();
    let mut agent: *mut LibharnessAgent = ptr::null_mut();
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_agent_new(&options, &mut agent, &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_CONFIG);
    assert!(agent.is_null());
    let document = take_json(error);
    assert_eq!(document["error"]["status"], LIBHARNESS_STATUS_CONFIG);
    assert_eq!(document["error"]["code"], "config");
    let message = document["error"]["message"].as_str().expect("message");
    assert!(message.contains("initial context requires"));
    assert!(!message.contains(&initial_text));
    assert!(!document.to_string().contains(secret));
}

fn session_lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug, Clone)]
enum SessionRead {
    Line(String),
    Eof,
    Shutdown,
    Error(String),
}

struct SessionTestState {
    reads: Mutex<VecDeque<SessionRead>>,
    held_text: Mutex<Option<CString>>,
    output: Mutex<Vec<(c_int, Vec<u8>)>>,
    clear_screen_calls: Mutex<usize>,
    tool_calls: Mutex<Vec<(String, Value)>>,
    policy_calls: Mutex<Vec<Value>>,
    events: Mutex<Vec<(c_int, Value)>>,
    last_tool_output: Mutex<Option<CString>>,
    last_deny_reason: Mutex<Option<CString>>,
    is_tty: AtomicBool,
    panic_read: AtomicBool,
    panic_write: AtomicBool,
    panic_is_tty: AtomicBool,
    panic_clear: AtomicBool,
    panic_tool: AtomicBool,
    panic_policy: AtomicBool,
    panic_observer: AtomicBool,
    external_frames: Mutex<VecDeque<String>>,
    held_external: Mutex<Option<CString>>,
    external_acks: Mutex<Vec<String>>,
    panic_external_next: AtomicBool,
    panic_external_ack: AtomicBool,
    fail_external_ack: AtomicBool,
    external_wake_fd: Mutex<Option<c_int>>,
    panic_external_wake: AtomicBool,
}

impl SessionTestState {
    fn new() -> Self {
        Self {
            reads: Mutex::new(VecDeque::new()),
            held_text: Mutex::new(None),
            output: Mutex::new(Vec::new()),
            clear_screen_calls: Mutex::new(0),
            tool_calls: Mutex::new(Vec::new()),
            policy_calls: Mutex::new(Vec::new()),
            events: Mutex::new(Vec::new()),
            last_tool_output: Mutex::new(None),
            last_deny_reason: Mutex::new(None),
            is_tty: AtomicBool::new(false),
            panic_read: AtomicBool::new(false),
            panic_write: AtomicBool::new(false),
            panic_is_tty: AtomicBool::new(false),
            panic_clear: AtomicBool::new(false),
            panic_tool: AtomicBool::new(false),
            panic_policy: AtomicBool::new(false),
            panic_observer: AtomicBool::new(false),
            external_frames: Mutex::new(VecDeque::new()),
            held_external: Mutex::new(None),
            external_acks: Mutex::new(Vec::new()),
            panic_external_next: AtomicBool::new(false),
            panic_external_ack: AtomicBool::new(false),
            fail_external_ack: AtomicBool::new(false),
            external_wake_fd: Mutex::new(None),
            panic_external_wake: AtomicBool::new(false),
        }
    }

    fn push_read(&self, event: SessionRead) {
        session_lock(&self.reads).push_back(event);
    }

    fn stream_text(&self, stream: c_int) -> String {
        let output = session_lock(&self.output);
        let mut bytes = Vec::new();
        for (kind, data) in output.iter() {
            if *kind == stream {
                bytes.extend_from_slice(data);
            }
        }
        String::from_utf8(bytes).expect("session output UTF-8")
    }

    fn stdout(&self) -> String {
        self.stream_text(LIBHARNESS_STREAM_STDOUT)
    }

    fn stderr(&self) -> String {
        self.stream_text(LIBHARNESS_STREAM_STDERR)
    }

    fn events_of_type(&self, event_type: c_int) -> Vec<Value> {
        session_lock(&self.events)
            .iter()
            .filter(|(kind, _)| *kind == event_type)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    fn events_snapshot(&self) -> Vec<(c_int, Value)> {
        session_lock(&self.events).clone()
    }

    fn tool_calls_snapshot(&self) -> Vec<(String, Value)> {
        session_lock(&self.tool_calls).clone()
    }

    fn push_external_frame(&self, frame: &str) {
        session_lock(&self.external_frames).push_back(frame.to_owned());
    }

    fn external_acks_snapshot(&self) -> Vec<String> {
        session_lock(&self.external_acks).clone()
    }
}

fn session_user_data(state: &SessionTestState) -> *mut c_void {
    (state as *const SessionTestState)
        .cast_mut()
        .cast::<c_void>()
}

fn set_held_text(state: &SessionTestState, text: &str) -> *const c_char {
    let value = CString::new(text).expect("borrowed callback text");
    let pointer = value.as_ptr();
    *session_lock(&state.held_text) = Some(value);
    pointer
}

unsafe extern "C-unwind" fn session_read_line_callback(
    user_data: *mut c_void,
    out_text: *mut *const c_char,
) -> c_int {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if !out_text.is_null() {
        unsafe { *out_text = ptr::null() };
    }
    if state.panic_read.load(Ordering::SeqCst) {
        panic!("line read callback panic");
    }
    let event = session_lock(&state.reads)
        .pop_front()
        .unwrap_or(SessionRead::Eof);
    match event {
        SessionRead::Line(text) => {
            if !out_text.is_null() {
                let pointer = set_held_text(state, &text);
                unsafe { *out_text = pointer };
            }
            LIBHARNESS_READ_LINE
        }
        SessionRead::Eof => LIBHARNESS_READ_EOF,
        SessionRead::Shutdown => LIBHARNESS_READ_SHUTDOWN,
        SessionRead::Error(text) => {
            if !out_text.is_null() {
                let pointer = set_held_text(state, &text);
                unsafe { *out_text = pointer };
            }
            LIBHARNESS_READ_ERROR
        }
    }
}

unsafe extern "C-unwind" fn session_write_output_callback(
    user_data: *mut c_void,
    stream: c_int,
    bytes: *const c_char,
    length: usize,
) -> c_int {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_write.load(Ordering::SeqCst) {
        panic!("output write callback panic");
    }
    if length == 0 {
        return 0;
    }
    if bytes.is_null() {
        return 1;
    }
    let data = unsafe { std::slice::from_raw_parts(bytes.cast::<u8>(), length) }.to_vec();
    session_lock(&state.output).push((stream, data));
    0
}

unsafe extern "C-unwind" fn session_is_tty_callback(user_data: *mut c_void) -> c_int {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_is_tty.load(Ordering::SeqCst) {
        panic!("is tty callback panic");
    }
    if state.is_tty.load(Ordering::SeqCst) {
        1
    } else {
        0
    }
}

unsafe extern "C-unwind" fn session_clear_screen_callback(user_data: *mut c_void) -> c_int {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_clear.load(Ordering::SeqCst) {
        panic!("clear screen callback panic");
    }
    *session_lock(&state.clear_screen_calls) += 1;
    0
}

unsafe extern "C-unwind" fn session_external_next_callback(
    user_data: *mut c_void,
) -> *const c_char {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_external_next.load(Ordering::SeqCst) {
        panic!("external message next callback panic");
    }
    let frame = session_lock(&state.external_frames).pop_front();
    match frame {
        Some(frame) => {
            let value = CString::new(frame).expect("external frame CString");
            let pointer = value.as_ptr();
            *session_lock(&state.held_external) = Some(value);
            pointer
        }
        None => ptr::null(),
    }
}

unsafe extern "C-unwind" fn session_external_ack_callback(
    user_data: *mut c_void,
    message_id: *const c_char,
) -> c_int {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_external_ack.load(Ordering::SeqCst) {
        panic!("external message acknowledge callback panic");
    }
    if message_id.is_null() {
        return 1;
    }
    let id = unsafe { CStr::from_ptr(message_id) }
        .to_str()
        .expect("external message id")
        .to_owned();
    session_lock(&state.external_acks).push(id);
    if state.fail_external_ack.load(Ordering::SeqCst) {
        1
    } else {
        0
    }
}

unsafe extern "C-unwind" fn session_tool_executor(
    user_data: *mut c_void,
    tool_name: *const c_char,
    arguments_json: *const c_char,
    out_is_error: *mut c_int,
) -> *const c_char {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_tool.load(Ordering::SeqCst) {
        panic!("tool executor callback panic");
    }
    let name = unsafe { CStr::from_ptr(tool_name) }
        .to_str()
        .expect("tool name")
        .to_owned();
    let arguments_text = unsafe { CStr::from_ptr(arguments_json) }
        .to_str()
        .expect("arguments")
        .to_owned();
    let arguments: Value = serde_json::from_str(&arguments_text).expect("arguments JSON");
    session_lock(&state.tool_calls).push((name.clone(), arguments.clone()));
    let (content, is_error) = if name == "echo" {
        match arguments.get("text").and_then(Value::as_str) {
            Some(text) => (format!("echo:{text}"), false),
            None => ("echo: text must be a string".to_owned(), true),
        }
    } else {
        (format!("{name}: unknown test tool"), true)
    };
    if !out_is_error.is_null() {
        unsafe { *out_is_error = if is_error { 1 } else { 0 } };
    }
    let value = CString::new(content).expect("tool output CString");
    let pointer = value.as_ptr();
    *session_lock(&state.last_tool_output) = Some(value);
    pointer
}

unsafe extern "C-unwind" fn session_observer_callback(
    user_data: *mut c_void,
    event_type: c_int,
    payload_json: *const c_char,
) {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_observer.load(Ordering::SeqCst) {
        panic!("observer callback panic");
    }
    let payload_text = unsafe { CStr::from_ptr(payload_json) }
        .to_str()
        .expect("observer payload");
    let payload: Value = serde_json::from_str(payload_text).expect("observer payload JSON");
    session_lock(&state.events).push((event_type, payload));
}

unsafe extern "C-unwind" fn session_deny_policy(
    user_data: *mut c_void,
    tool_call_json: *const c_char,
    out_deny_reason: *mut *const c_char,
) -> c_int {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_policy.load(Ordering::SeqCst) {
        panic!("policy callback panic");
    }
    let call_text = unsafe { CStr::from_ptr(tool_call_json) }
        .to_str()
        .expect("policy call");
    let call: Value = serde_json::from_str(call_text).expect("policy call JSON");
    session_lock(&state.policy_calls).push(call);
    let reason = CString::new("blocked by session policy").expect("deny reason");
    let pointer = reason.as_ptr();
    *session_lock(&state.last_deny_reason) = Some(reason);
    if !out_deny_reason.is_null() {
        unsafe { *out_deny_reason = pointer };
    }
    1
}

fn session_io() -> LibharnessSessionIo {
    LibharnessSessionIo {
        read_line: Some(session_read_line_callback),
        write_output: Some(session_write_output_callback),
        is_tty: Some(session_is_tty_callback),
        clear_screen: Some(session_clear_screen_callback),
    }
}

fn session_options_with(
    config_json: *const c_char,
    tools_json: *const c_char,
) -> LibharnessSessionOptions {
    LibharnessSessionOptions {
        config_json,
        tools_json,
        tool_executor: None,
        observer_tee: None,
        policy: None,
        user_data: ptr::null_mut(),
        initial_context: ptr::null(),
        program_label: ptr::null(),
        one_shot_prompt: ptr::null(),
        redaction_secrets_json: ptr::null(),
        io: ptr::null(),
        build_info_json: ptr::null(),
        config_path: ptr::null(),
        external_message_next: None,
        external_message_ack: None,
        external_message_wake: None,
    }
}

fn run_session_call(options: *const LibharnessSessionOptions) -> (c_int, c_int, Option<Value>) {
    let mut exit_code: c_int = -1;
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_session_run(options, &mut exit_code, &mut error) };
    let error_document = if error.is_null() {
        None
    } else {
        Some(take_json(error))
    };
    (status, exit_code, error_document)
}

fn expect_session_error(options: *const LibharnessSessionOptions, expected_status: c_int) -> Value {
    let (status, exit_code, error) = run_session_call(options);
    assert_eq!(status, expected_status);
    assert_eq!(exit_code, 0);
    let document = error.expect("session error JSON");
    assert_eq!(document["error"]["status"], expected_status);
    assert!(document["error"]["code"].is_string());
    assert!(document["error"]["message"].is_string());
    document
}


fn session_build_info_output(build_info_json: Option<&str>, config_path: Option<&str>) -> Value {
    let (base_url, captured) = spawn_server(vec![
        ResponseSpec::sse(tool_call_events(&[("call_info", "build_info", "{}")])),
        ResponseSpec::sse(text_events("info complete", "stop")),
    ]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("info-test");
    let prompt_c = c_string("show info");
    let build_info_c = build_info_json.map(c_string);
    let config_path_c = config_path.map(c_string);
    let mut io = session_io();
    io.read_line = None;
    let state = Box::new(SessionTestState::new());
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.one_shot_prompt = prompt_c.as_ptr();
    options.program_label = program_c.as_ptr();
    options.io = &io;
    options.user_data = session_user_data(&state);
    options.build_info_json = build_info_c.as_ref().map_or(ptr::null(), |value| value.as_ptr());
    options.config_path = config_path_c.as_ref().map_or(ptr::null(), |value| value.as_ptr());
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert!(state.stdout().contains("info complete"), "{}", state.stdout());
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let first = requests[0].json();
    let tools = first["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["function"]["name"], "build_info");
    assert_eq!(
        tools[0]["function"]["description"],
        "Return build and configuration information for this harness."
    );
    assert_eq!(
        tools[0]["function"]["parameters"],
        json!({"type": "object", "properties": {}})
    );
    let second = requests[1].json();
    let messages = second["messages"].as_array().expect("messages array");
    let tool_message = messages
        .iter()
        .find(|message| message["role"] == "tool")
        .expect("tool result message");
    let content_text = tool_message["content"].as_str().expect("tool content");
    assert!(!content_text.contains("secret-token"));
    serde_json::from_str(content_text).expect("build_info output JSON")
}

#[test]
fn session_build_info_without_input_returns_nested_libharness_only() {
    let output = session_build_info_output(None, None);
    assert_eq!(
        output,
        json!({
            "libharness": {
                "version": build_info::VERSION,
                "commit": build_info::COMMIT
            }
        })
    );
}

#[test]
fn session_build_info_with_input_returns_core_config_path_and_extra_values() {
    let input = json!({
        "version": "1.2.3",
        "commit": "abc123",
        "text": "value",
        "count": 7,
        "enabled": true,
        "missing": null,
        "items": ["a", 2, false],
        "nested": {"inner": "ok", "number": 4}
    })
    .to_string();
    let output = session_build_info_output(Some(&input), Some("/config/harness/config.json"));
    assert_eq!(
        output,
        json!({
            "version": "1.2.3",
            "commit": "abc123",
            "configPath": "/config/harness/config.json",
            "libharness": {
                "version": build_info::VERSION,
                "commit": build_info::COMMIT
            },
            "text": "value",
            "count": 7,
            "enabled": true,
            "missing": null,
            "items": ["a", 2, false],
            "nested": {"inner": "ok", "number": 4}
        })
    );
}

#[test]
fn session_build_info_input_omits_absent_or_empty_config_path() {
    let input = json!({"version": "1.2.3", "commit": "abc123"}).to_string();
    let expected = json!({
        "version": "1.2.3",
        "commit": "abc123",
        "libharness": {
            "version": build_info::VERSION,
            "commit": build_info::COMMIT
        }
    });
    assert_eq!(session_build_info_output(Some(&input), None), expected);
    assert_eq!(session_build_info_output(Some(&input), Some("")), expected);
}

#[test]
fn session_config_path_without_build_info_emits_only_config_path_and_libharness() {
    let output = session_build_info_output(None, Some("/tmp/harness/config.json"));
    assert_eq!(
        output,
        json!({
            "configPath": "/tmp/harness/config.json",
            "libharness": {
                "version": build_info::VERSION,
                "commit": build_info::COMMIT
            }
        })
    );
}

#[test]
fn session_build_info_invalid_input_fails_startup_without_echoing_values() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("info-test");
    let prompt_c = c_string("show info");
    let cases = [
        (
            "{not json secret-token-value",
            "invalid build info: malformed JSON",
        ),
        (
            r#"["secret-token-value"]"#,
            "invalid build info: top-level value must be a JSON object",
        ),
        (
            r#"{"commit":"abc123"}"#,
            "invalid build info: version must be a non-empty string",
        ),
        (
            r#"{"version":"","commit":"abc123"}"#,
            "invalid build info: version must be a non-empty string",
        ),
        (
            r#"{"version":"1.2.3"}"#,
            "invalid build info: commit must be a non-empty string",
        ),
        (
            r#"{"version":"1.2.3","commit":""}"#,
            "invalid build info: commit must be a non-empty string",
        ),
        (
            r#"{"version":"1.2.3","commit":"abc123","configPath":"secret-token-value"}"#,
            "invalid build info: extra key is reserved",
        ),
        (
            r#"{"version":"1.2.3","commit":"abc123","libharness":"secret-token-value"}"#,
            "invalid build info: extra key is reserved",
        ),
    ];
    for (input, expected) in cases {
        let input_c = c_string(input);
        let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
        options.program_label = program_c.as_ptr();
        options.one_shot_prompt = prompt_c.as_ptr();
        options.build_info_json = input_c.as_ptr();
        let error = expect_session_error(&options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
        assert_eq!(error["error"]["code"], "invalid_argument");
        assert_eq!(error["error"]["message"], expected, "input {input}");
        let rendered = error.to_string();
        assert!(!rendered.contains("secret-token"));
        assert!(!rendered.contains("secret-token-value"));
    }
}

#[test]
fn session_rejects_downstream_build_info_tool_definition() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_text =
        json!([{"type": "function", "function": {"name": "build_info"}}]).to_string();
    let tools_c = c_string(&tools_text);
    let program_c = c_string("info-test");
    let prompt_c = c_string("show info");
    let state = Box::new(SessionTestState::new());
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(session_tool_executor);
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    let error = expect_session_error(&options, LIBHARNESS_STATUS_CONFIG);
    assert_eq!(error["error"]["code"], "config");
    let message = error["error"]["message"].as_str().expect("message");
    assert!(message.contains("build_info"), "{message}");
    assert!(message.contains("already registered"), "{message}");
}

#[test]
fn session_one_shot_injected_io_renders_response_stats_and_initial_context() {
    let (base_url, captured) = spawn_server(vec![ResponseSpec::sse(text_events(
        "one shot response",
        "stop",
    ))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("session-test");
    let prompt_c = c_string("hello one shot");
    let initial_c = c_string("startup snapshot");
    let mut io = session_io();
    io.read_line = None;
    let state = Box::new(SessionTestState::new());
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.initial_context = initial_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    assert!(stdout.contains("one shot response"), "{stdout}");
    assert!(stdout.contains("[stats] assistant step=1"), "{stdout}");
    assert!(!stdout.contains("[stats] summary"), "{stdout}");
    assert!(!stdout.contains("[I]> "), "{stdout}");
    assert!(!stdout.contains("\x1b["), "{stdout}");
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["content"], "startup snapshot");
    assert_eq!(messages[2]["content"], "hello one shot");
    drop(requests);
}

#[test]
fn session_repl_injected_io_colors_tool_lines_stats_summary_and_observer_tee() {
    let mut first_events = vec![json!({
        "choices": [{"index": 0, "delta": {"content": "calling"}}]
    })];
    first_events.extend(tool_call_events(&[(
        "call_1",
        "echo",
        "{\"text\":\"Ada\"}",
    )]));
    first_events.push(usage_event(10, 2));
    let mut second_events = text_events("done", "stop");
    second_events.push(usage_event(20, 4));
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let config_text = json!({
        "apiToken": "secret-token",
        "baseUrl": format!("{base_url}/v1"),
        "model": "deepseek-v4.1-flash",
        "systemPrompt": "You are a test assistant.",
        "contextWindowTokens": 100000,
        "reservedOutputTokens": 1000,
        "safetyMarginTokens": 64,
        "maxToolOutputBytes": 16384,
        "maxToolRounds": 4,
        "textColor": "#ff0000",
        "thinkingTextColor": "#ff0000",
        "toolCallColor": "#00ff00",
        "agentResponseColor": "#0000ff",
        "notificationColor": "#ff00ff"
    })
    .to_string();
    let config_c = c_string(&config_text);
    let tools_text = echo_tools_json();
    let tools_c = c_string(&tools_text);
    let program_c = c_string("session-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.is_tty.store(true, Ordering::SeqCst);
    state.push_read(SessionRead::Line("greet Ada".to_owned()));
    state.push_read(SessionRead::Line("/exit".to_owned()));
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(session_tool_executor);
    options.observer_tee = Some(session_observer_callback);
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    assert!(
        stdout.contains("\x1b[38;5;46m[echo] {\"text\":\"Ada\"}\x1b[0m"),
        "{stdout:?}"
    );
    assert!(stdout.contains("\x1b[38;5;196m  echo:Ada\x1b[0m"), "{stdout:?}");
    assert!(stdout.contains("\x1b[38;5;21mdone\x1b[0m"), "{stdout:?}");
    assert!(stdout.contains("[stats] summary"), "{stdout}");
    assert!(stdout.contains("turns=1"), "{stdout}");
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    let tool_calls = state.tool_calls_snapshot();
    assert_eq!(tool_calls.len(), 1);
    assert_eq!(tool_calls[0].0, "echo");
    assert_eq!(tool_calls[0].1, json!({"text": "Ada"}));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    drop(requests);
    let started = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_STARTED);
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["name"], "echo");
    assert_eq!(started[0]["arguments"], "{\"text\":\"Ada\"}");
    let finished = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_FINISHED);
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0]["content"], "echo:Ada");
    assert_eq!(finished[0]["is_error"], false);
    let turns = state.events_of_type(LIBHARNESS_EVENT_TURN_FINISHED);
    assert_eq!(turns.len(), 2);
    let text_events = state.events_of_type(LIBHARNESS_EVENT_TEXT);
    assert_eq!(text_events[0]["delta"], "calling");
    assert_eq!(text_events[1]["delta"], "done");
    assert!(!state.events_of_type(LIBHARNESS_EVENT_CONTEXT_PRUNED).is_empty());
}

#[test]
fn session_repl_injected_io_clear_eof_shutdown_and_read_error_paths() {
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("after clear", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("session-test");
    let io = session_io();

    let state = Box::new(SessionTestState::new());
    state.push_read(SessionRead::Line("/clear".to_owned()));
    state.push_read(SessionRead::Line("hi".to_owned()));
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert_eq!(*session_lock(&state.clear_screen_calls), 1);
    let stdout = state.stdout();
    assert!(stdout.contains("after clear"), "{stdout}");
    assert!(stdout.contains("[stats] summary"), "{stdout}");
    assert!(stdout.contains("turns=1"), "{stdout}");
    assert!(!stdout.contains("\x1b["), "{stdout}");
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    assert_eq!(captured.lock().expect("captured lock").len(), 1);

    let eof_state = Box::new(SessionTestState::new());
    eof_state.push_read(SessionRead::Eof);
    let mut eof_options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    eof_options.user_data = session_user_data(&eof_state);
    eof_options.program_label = program_c.as_ptr();
    eof_options.io = &io;
    let (status, exit_code, error) = run_session_call(&eof_options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert!(eof_state.stderr().is_empty(), "{}", eof_state.stderr());
    let eof_stdout = eof_state.stdout();
    assert!(eof_stdout.contains("[stats] summary"), "{eof_stdout}");
    assert!(eof_stdout.contains("turns=0"), "{eof_stdout}");

    let shutdown_state = Box::new(SessionTestState::new());
    shutdown_state.push_read(SessionRead::Shutdown);
    let mut shutdown_options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    shutdown_options.user_data = session_user_data(&shutdown_state);
    shutdown_options.program_label = program_c.as_ptr();
    shutdown_options.io = &io;
    let (status, exit_code, error) = run_session_call(&shutdown_options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert_eq!(
        shutdown_state.stderr(),
        "session-test: shutting down gracefully (press Ctrl+C again to force exit)\n"
    );
    assert!(shutdown_state.stdout().contains("[stats] summary"));

    let error_state = Box::new(SessionTestState::new());
    error_state.push_read(SessionRead::Error("input failed".to_owned()));
    let mut error_options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    error_options.user_data = session_user_data(&error_state);
    error_options.program_label = program_c.as_ptr();
    error_options.io = &io;
    let (status, exit_code, error) = run_session_call(&error_options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert_eq!(error_state.stderr(), "session-test: input failed\n");
}

#[test]
fn session_redaction_applies_to_output_tools_and_observer_tee() {
    let api_token = "api-token-secret-123";
    let host_secret = "bridge-secret-key";
    let mut first_events = vec![json!({
        "choices": [{"index": 0, "delta": {"content": "calling"}}]
    })];
    first_events.extend(tool_call_events(&[(
        "call_1",
        "echo",
        "{\"text\":\"bridge-secret-key\"}",
    )]));
    first_events.push(usage_event(10, 2));
    let second_events = vec![
        json!({"choices": [{"index": 0, "delta": {"content": "api-token-sec"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "ret-123"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": " and bridge-"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "secret-key done"}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        usage_event(20, 4),
    ];
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let config_text = config_json(&base_url, api_token);
    let config_c = c_string(&config_text);
    let tools_text = echo_tools_json();
    let tools_c = c_string(&tools_text);
    let program_c = c_string("session-test");
    let secrets_c = c_string(&json!([host_secret]).to_string());
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.push_read(SessionRead::Line("go".to_owned()));
    state.push_read(SessionRead::Line("/exit".to_owned()));
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(session_tool_executor);
    options.observer_tee = Some(session_observer_callback);
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.redaction_secrets_json = secrets_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    let stderr = state.stderr();
    assert!(!stdout.contains(api_token), "{stdout}");
    assert!(!stdout.contains(host_secret), "{stdout}");
    assert!(stdout.contains("[REDACTED] and [REDACTED] done"), "{stdout}");
    assert!(stdout.contains("echo:[REDACTED]"), "{stdout}");
    assert!(!stderr.contains(api_token), "{stderr}");
    assert!(!stderr.contains(host_secret), "{stderr}");
    let events = state.events_snapshot();
    assert!(!events.is_empty());
    for (_, payload) in &events {
        let rendered = payload.to_string();
        assert!(!rendered.contains(api_token), "{rendered}");
        assert!(!rendered.contains(host_secret), "{rendered}");
    }
    let started = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_STARTED);
    assert_eq!(started.len(), 1);
    let started_args = started[0]["arguments"].as_str().expect("arguments");
    assert!(started_args.contains("[REDACTED]"), "{started_args}");
    let finished = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_FINISHED);
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0]["content"], "echo:[REDACTED]");
    assert_eq!(captured.lock().expect("captured lock").len(), 2);
}

#[test]
fn session_setup_validation_errors_are_structured_and_secret_free() {
    let secret = "validation-secret-token";
    let valid_config_text = config_json("http://127.0.0.1:1", secret);
    let valid_config = c_string(&valid_config_text);
    let empty_tools = c_string("[]");
    let echo_tools = c_string(&echo_tools_json());
    let program_label = c_string("session-test");
    let prompt = c_string("prompt");
    let io = session_io();
    let state = Box::new(SessionTestState::new());

    let mut options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_label.as_ptr();
    options.io = &io;

    let mut exit_code: c_int = -1;
    let mut error: *mut c_char = ptr::null_mut();
    let status = unsafe { libharness_session_run(&options, ptr::null_mut(), &mut error) };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    let document = take_json(error);
    assert!(
        document["error"]["message"]
            .as_str()
            .expect("message")
            .contains("out_exit_code")
    );

    let null_document = expect_session_error(ptr::null(), LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert_eq!(null_document["error"]["code"], "invalid_argument");

    let status = unsafe { libharness_session_run(ptr::null(), &mut exit_code, ptr::null_mut()) };
    assert_eq!(status, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert_eq!(exit_code, 0);

    let mut null_config = session_options_with(ptr::null(), empty_tools.as_ptr());
    null_config.program_label = program_label.as_ptr();
    null_config.io = &io;
    let document = expect_session_error(&null_config, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(
        document["error"]["message"]
            .as_str()
            .expect("message")
            .contains("options.config_json")
    );

    let malformed_config = c_string("{");
    let mut malformed_options = session_options_with(malformed_config.as_ptr(), empty_tools.as_ptr());
    malformed_options.program_label = program_label.as_ptr();
    malformed_options.io = &io;
    expect_session_error(&malformed_options, LIBHARNESS_STATUS_CONFIG);

    let invalid_color_text = json!({
        "apiToken": secret,
        "baseUrl": "http://127.0.0.1:1/v1",
        "textColor": "#12345"
    })
    .to_string();
    let invalid_color = c_string(&invalid_color_text);
    let mut color_options = session_options_with(invalid_color.as_ptr(), empty_tools.as_ptr());
    color_options.program_label = program_label.as_ptr();
    color_options.io = &io;
    let color_error = expect_session_error(&color_options, LIBHARNESS_STATUS_CONFIG);
    assert!(!color_error.to_string().contains(secret));
    assert!(
        color_error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("textColor")
    );

    let mut null_tools = session_options_with(valid_config.as_ptr(), ptr::null());
    null_tools.program_label = program_label.as_ptr();
    null_tools.io = &io;
    expect_session_error(&null_tools, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let malformed_tools = c_string("{");
    let mut malformed_tools_options =
        session_options_with(valid_config.as_ptr(), malformed_tools.as_ptr());
    malformed_tools_options.program_label = program_label.as_ptr();
    malformed_tools_options.io = &io;
    expect_session_error(&malformed_tools_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let secret_tools_text = format!(
        "[{{\"type\":\"function\",\"{secret}\":1,\"function\":{{\"name\":\"a\"}}}}]"
    );
    let secret_tools = c_string(&secret_tools_text);
    let mut secret_tools_options =
        session_options_with(valid_config.as_ptr(), secret_tools.as_ptr());
    secret_tools_options.program_label = program_label.as_ptr();
    secret_tools_options.io = &io;
    let tools_error = expect_session_error(&secret_tools_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(!tools_error.to_string().contains(secret));

    let mut missing_executor = session_options_with(valid_config.as_ptr(), echo_tools.as_ptr());
    missing_executor.program_label = program_label.as_ptr();
    missing_executor.io = &io;
    expect_session_error(&missing_executor, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let mut null_label = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    null_label.one_shot_prompt = prompt.as_ptr();
    null_label.io = &io;
    expect_session_error(&null_label, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let empty_label = c_string("   ");
    let mut empty_label_options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    empty_label_options.program_label = empty_label.as_ptr();
    empty_label_options.io = &io;
    let label_error = expect_session_error(&empty_label_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(!label_error.to_string().contains(secret));

    for prompt_text in ["", "   "] {
        let bad_prompt = c_string(prompt_text);
        let mut prompt_options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
        prompt_options.program_label = program_label.as_ptr();
        prompt_options.one_shot_prompt = bad_prompt.as_ptr();
        prompt_options.io = &io;
        expect_session_error(&prompt_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    }

    for secrets_text in ["{}", "[1]", "{bad"] {
        let bad_secrets = c_string(secrets_text);
        let mut secret_options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
        secret_options.program_label = program_label.as_ptr();
        secret_options.redaction_secrets_json = bad_secrets.as_ptr();
        secret_options.io = &io;
        let document = expect_session_error(&secret_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
        assert!(!document.to_string().contains(secret));
    }

    let mut missing_writer_io = session_io();
    missing_writer_io.write_output = None;
    let mut writer_options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    writer_options.program_label = program_label.as_ptr();
    writer_options.io = &missing_writer_io;
    expect_session_error(&writer_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let mut missing_reader_io = session_io();
    missing_reader_io.read_line = None;
    let mut reader_options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    reader_options.program_label = program_label.as_ptr();
    reader_options.io = &missing_reader_io;
    expect_session_error(&reader_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);

    let invalid_utf8 = CString::new(vec![0xffu8]).expect("invalid utf8 CString");
    let mut initial_options = session_options_with(valid_config.as_ptr(), empty_tools.as_ptr());
    initial_options.program_label = program_label.as_ptr();
    initial_options.one_shot_prompt = prompt.as_ptr();
    initial_options.initial_context = invalid_utf8.as_ptr();
    initial_options.io = &io;
    let initial_error = expect_session_error(&initial_options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert!(
        initial_error["error"]["message"]
            .as_str()
            .expect("message")
            .contains("options.initial_context")
    );
    assert!(!initial_error.to_string().contains(secret));
}

#[test]
fn session_initial_context_overflow_returns_setup_error_without_secret() {
    let secret = "session-overflow-secret";
    let config_text = json!({
        "apiToken": secret,
        "baseUrl": "http://127.0.0.1:1/v1",
        "model": "unknown-test-model",
        "contextWindowTokens": 200,
        "reservedOutputTokens": 20,
        "safetyMarginTokens": 1,
        "maxToolOutputBytes": 16384,
        "maxToolRounds": 4
    })
    .to_string();
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("session-test");
    let prompt_c = c_string("hi");
    let initial_c = c_string(&"x".repeat(1000));
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.initial_context = initial_c.as_ptr();
    options.io = &io;
    let document = expect_session_error(&options, LIBHARNESS_STATUS_CONFIG);
    assert!(
        document["error"]["message"]
            .as_str()
            .expect("message")
            .contains("initial context")
    );
    assert!(!document.to_string().contains(secret));
    assert!(state.stdout().is_empty());
    assert!(state.stderr().is_empty());
}

#[test]
fn session_callback_panics_are_contained() {
    let tools_text = echo_tools_json();
    let tools_c = c_string(&tools_text);
    let program_c = c_string("session-test");
    let prompt_c = c_string("go");
    let io = session_io();

    let first_events = tool_call_events(&[("call_1", "echo", "{\"text\":\"Ada\"}")]);
    let second_events = text_events("recovered after tool panic", "stop");
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let state = Box::new(SessionTestState::new());
    state.panic_tool.store(true, Ordering::SeqCst);
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(session_tool_executor);
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert!(state.stdout().contains("recovered after tool panic"));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    let tool_message = second_messages
        .iter()
        .find(|message| message["role"] == "tool")
        .expect("tool message");
    assert!(
        tool_message["content"]
            .as_str()
            .expect("content")
            .contains("tool executor panicked")
    );
    drop(requests);

    let first_events = tool_call_events(&[("call_1", "echo", "{\"text\":\"Ada\"}")]);
    let second_events = text_events("recovered after policy panic", "stop");
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(first_events), ResponseSpec::sse(second_events)]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let state = Box::new(SessionTestState::new());
    state.panic_policy.store(true, Ordering::SeqCst);
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.tool_executor = Some(session_tool_executor);
    options.policy = Some(session_deny_policy);
    options.observer_tee = Some(session_observer_callback);
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert!(state.stdout().contains("recovered after policy panic"));
    assert!(state.tool_calls_snapshot().is_empty());
    assert_eq!(captured.lock().expect("captured lock").len(), 2);
    let finished = state.events_of_type(LIBHARNESS_EVENT_TOOL_CALL_FINISHED);
    assert_eq!(finished.len(), 1);
    assert_eq!(finished[0]["content"], "tool call denied: policy callback panicked");
    assert_eq!(finished[0]["is_error"], true);

    let (base_url, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("observer panic ok", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let empty_tools = c_string("[]");
    let state = Box::new(SessionTestState::new());
    state.panic_observer.store(true, Ordering::SeqCst);
    let mut options = session_options_with(config_c.as_ptr(), empty_tools.as_ptr());
    options.observer_tee = Some(session_observer_callback);
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert!(state.stdout().contains("observer panic ok"));

    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let state = Box::new(SessionTestState::new());
    state.panic_read.store(true, Ordering::SeqCst);
    let mut options = session_options_with(config_c.as_ptr(), empty_tools.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert_eq!(state.stderr(), "session-test: line input callback panicked\n");

    let (base_url, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("plain after tty panic", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let state = Box::new(SessionTestState::new());
    state.panic_is_tty.store(true, Ordering::SeqCst);
    let mut options = session_options_with(config_c.as_ptr(), empty_tools.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    assert!(stdout.contains("plain after tty panic"), "{stdout}");
    assert!(!stdout.contains("\x1b["), "{stdout}");

    let state = Box::new(SessionTestState::new());
    state.panic_clear.store(true, Ordering::SeqCst);
    state.push_read(SessionRead::Line("/clear".to_owned()));
    state.push_read(SessionRead::Line("/exit".to_owned()));
    let mut options = session_options_with(config_c.as_ptr(), empty_tools.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert_eq!(
        state.stderr(),
        "session-test: clear screen: clear screen callback panicked\n"
    );

    let state = Box::new(SessionTestState::new());
    state.panic_write.store(true, Ordering::SeqCst);
    state.push_read(SessionRead::Line("/exit".to_owned()));
    let mut options = session_options_with(config_c.as_ptr(), empty_tools.as_ptr());
    options.user_data = session_user_data(&state);
    options.program_label = program_c.as_ptr();
    options.io = &io;
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
}

#[test]
#[ignore]
fn default_stdio_child_helper() {
    let Ok(base_url) = std::env::var("LIBHARNESS_SESSION_CHILD_BASE_URL") else {
        return;
    };
    let config_text = config_json(&base_url, "child-secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("child-session");
    let prompt_text = std::env::var("LIBHARNESS_SESSION_CHILD_PROMPT").ok();
    let prompt_c = prompt_text.as_deref().map(c_string);
    let options = LibharnessSessionOptions {
        config_json: config_c.as_ptr(),
        tools_json: tools_c.as_ptr(),
        tool_executor: None,
        observer_tee: None,
        policy: None,
        user_data: ptr::null_mut(),
        initial_context: ptr::null(),
        program_label: program_c.as_ptr(),
        one_shot_prompt: prompt_c.as_ref().map_or(ptr::null(), |text| text.as_ptr()),
        redaction_secrets_json: ptr::null(),
        io: ptr::null(),
        build_info_json: ptr::null(),
        config_path: ptr::null(),
        external_message_next: None,
        external_message_ack: None,
        external_message_wake: None,
    };
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
}

#[test]
fn session_default_stdio_paths_work_through_child_helper() {
    let executable = std::env::current_exe().expect("current test executable");

    let (base_url, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("child one shot ok", "stop"))]);
    let output = Command::new(&executable)
        .args(["--exact", "default_stdio_child_helper", "--ignored", "--nocapture"])
        .env("LIBHARNESS_SESSION_CHILD_BASE_URL", &base_url)
        .env("LIBHARNESS_SESSION_CHILD_PROMPT", "child prompt")
        .stdin(Stdio::null())
        .output()
        .expect("run one-shot child");
    assert!(
        output.status.success(),
        "status {:?} stdout {} stderr {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("child stdout utf8");
    assert!(stdout.contains("child one shot ok"), "{stdout}");
    assert!(stdout.contains("[stats] assistant step=1"), "{stdout}");
    assert!(!stdout.contains("[stats] summary"), "{stdout}");

    let (base_url, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("child repl ok", "stop"))]);
    let mut child = Command::new(&executable)
        .args(["--exact", "default_stdio_child_helper", "--ignored", "--nocapture"])
        .env("LIBHARNESS_SESSION_CHILD_BASE_URL", &base_url)
        .env_remove("LIBHARNESS_SESSION_CHILD_PROMPT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn repl child");
    child
        .stdin
        .as_mut()
        .expect("child stdin")
        .write_all(b"hi from child\n/exit\n")
        .expect("write child stdin");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("wait child");
    assert!(
        output.status.success(),
        "status {:?} stdout {} stderr {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("child repl stdout utf8");
    assert!(stdout.contains("child repl ok"), "{stdout}");
    assert!(stdout.contains("[stats] summary"), "{stdout}");
    assert!(stdout.contains("turns=1"), "{stdout}");
}

unsafe extern "C-unwind" fn session_external_wake_callback(
    user_data: *mut c_void,
    wake_fd: c_int,
) {
    let state = unsafe { &*(user_data as *const SessionTestState) };
    if state.panic_external_wake.load(Ordering::SeqCst) {
        panic!("external message wake callback panic");
    }
    *session_lock(&state.external_wake_fd) = Some(wake_fd);
}

fn external_frame(id: &str, text: &str) -> String {
    json!({
        "id": id,
        "source": "scheduler",
        "kind": "job_fired",
        "text": text,
        "metadata": {"job_id": "job-1", "outcome": "fired"}
    })
    .to_string()
}

fn external_session_options(
    config_json: *const c_char,
    tools_json: *const c_char,
    program_label: *const c_char,
) -> LibharnessSessionOptions {
    let mut options = session_options_with(config_json, tools_json);
    options.program_label = program_label;
    options.external_message_next = Some(session_external_next_callback);
    options.external_message_ack = Some(session_external_ack_callback);
    options
}

#[test]
fn session_external_message_callbacks_share_pending_user_turn_and_ack_batch() {
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("combined handled", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.push_external_frame(&external_frame("evt-1", "job completed"));
    state.push_external_frame(&external_frame("evt-2", "second job completed"));
    state.push_read(SessionRead::Line("next line".to_owned()));
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    assert!(stdout.contains("combined handled"), "{stdout}");
    assert!(stdout.contains("[notification] job completed"), "{stdout}");
    assert!(stdout.contains("[notification] second job completed"), "{stdout}");
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    assert_eq!(state.external_acks_snapshot(), vec!["evt-1", "evt-2"]);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[1]["content"], "next line");
    for (index, id) in ["evt-1", "evt-2"].iter().enumerate() {
        let content = messages[index + 2]["content"].as_str().expect("content");
        assert!(content.starts_with("[synthetic_event "), "{content}");
        assert!(content.contains("origin=\"external\""), "{content}");
        assert!(content.contains(&format!("id=\"{id}\"")), "{content}");
        assert!(content.contains("job completed"), "{content}");
    }
}

#[test]
fn session_external_message_callbacks_deliver_idle_batch_before_eof_exit() {
    let (base_url, captured) = spawn_server(vec![ResponseSpec::sse(text_events(
        "idle batch handled",
        "stop",
    ))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.push_external_frame(&external_frame("evt-idle-1", "idle first"));
    state.push_external_frame(&external_frame("evt-idle-2", "idle second"));
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    assert!(stdout.contains("idle batch handled"), "{stdout}");
    assert!(stdout.contains("[notification] idle first"), "{stdout}");
    assert!(stdout.contains("[notification] idle second"), "{stdout}");
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    assert_eq!(
        state.external_acks_snapshot(),
        vec!["evt-idle-1", "evt-idle-2"]
    );
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"].to_string();
    assert!(messages.contains("evt-idle-1"), "{messages}");
    assert!(messages.contains("evt-idle-2"), "{messages}");
}

#[test]
fn session_external_message_callbacks_are_not_polled_in_one_shot_mode() {
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("one shot handled", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let prompt_c = c_string("hello one shot");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.push_external_frame(&external_frame("evt-one-shot", "must not poll"));
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    options.one_shot_prompt = prompt_c.as_ptr();
    options.external_message_wake = Some(session_external_wake_callback);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let stdout = state.stdout();
    assert!(stdout.contains("one shot handled"), "{stdout}");
    assert!(!stdout.contains("[notification]"), "{stdout}");
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    assert!(state.external_acks_snapshot().is_empty());
    assert_eq!(session_lock(&state.external_frames).len(), 1);
    assert!(session_lock(&state.external_wake_fd).is_none());
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let body = requests[0].json()["messages"].to_string();
    assert!(body.contains("hello one shot"), "{body}");
    assert!(!body.contains("evt-one-shot"), "{body}");
}

#[test]
fn session_external_message_callbacks_must_be_provided_together() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let prompt_c = c_string("show");
    for missing_next in [true, false] {
        let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
        options.program_label = program_c.as_ptr();
        options.one_shot_prompt = prompt_c.as_ptr();
        if missing_next {
            options.external_message_ack = Some(session_external_ack_callback);
        } else {
            options.external_message_next = Some(session_external_next_callback);
        }
        let error = expect_session_error(&options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
        assert_eq!(error["error"]["code"], "invalid_argument");
        let message = error["error"]["message"].as_str().expect("message");
        assert!(message.contains("external_message_next"), "{message}");
        assert!(message.contains("external_message_ack"), "{message}");
        assert!(message.contains("together"), "{message}");
        assert!(!error.to_string().contains("secret-token"));
    }
}

#[test]
fn session_external_message_malformed_frames_fail_without_echoing_values() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let oversized = format!(
        "{{\"id\":\"evt-1\",\"source\":\"scheduler\",\"kind\":\"job_fired\",\"text\":\"{}\",\"metadata\":{{}}}}",
        "x".repeat(70_000)
    );
    let cases: Vec<(&str, &str)> = vec![
        ("{not json secret-token-value", "malformed JSON"),
        ("[\"secret-token-value\"]", "top-level value must be a JSON object"),
        (
            "{\"source\":\"scheduler\",\"kind\":\"job_fired\",\"text\":\"secret-token-value\",\"metadata\":{}}",
            "`id` must be a non-empty string",
        ),
        (
            "{\"id\":\"   \",\"source\":\"scheduler\",\"kind\":\"job_fired\",\"text\":\"t\",\"metadata\":{}}",
            "`id` must be a non-empty string",
        ),
        (
            "{\"id\":\"evt-1\",\"source\":\"scheduler\",\"kind\":\"job_fired\",\"text\":\"t\"}",
            "`metadata` must be a JSON object",
        ),
        (
            "{\"id\":\"evt-1\",\"source\":\"scheduler\",\"kind\":\"job_fired\",\"text\":\"t\",\"metadata\":[]}",
            "`metadata` must be a JSON object",
        ),
        (
            "{\"id\":\"evt-1\",\"source\":\"scheduler\",\"kind\":\"job_fired\",\"text\":\"t\",\"metadata\":{},\"extra\":\"secret-token-value\"}",
            "unknown field",
        ),
        (oversized.as_str(), "exceeds maximum size"),
    ];
    for (frame, expected) in cases {
        let io = session_io();
        let state = Box::new(SessionTestState::new());
        state.push_external_frame(frame);
        let mut options =
            external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
        options.io = &io;
        options.user_data = session_user_data(&state);
        let (status, exit_code, error) = run_session_call(&options);
        assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
        assert_eq!(exit_code, 1, "{expected}: {error:?}");
        assert!(error.is_none());
        let stderr = state.stderr();
        assert!(stderr.contains("invalid external message frame"), "{stderr}");
        assert!(stderr.contains(expected), "{expected}: {stderr}");
        assert!(!stderr.contains("secret-token"), "{stderr}");
        assert!(!stderr.contains("secret-token-value"), "{stderr}");
        assert!(!stderr.contains("xxxxxxx"), "{stderr}");
        assert!(state.external_acks_snapshot().is_empty());
    }
}

#[test]
fn session_external_message_callback_panics_are_contained() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.panic_external_next.store(true, Ordering::SeqCst);
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert!(
        state.stderr().contains("external message callback panicked"),
        "{}",
        state.stderr()
    );

    let (base_url, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("handled", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let program_c = c_string("external-test");
    let state = Box::new(SessionTestState::new());
    state.push_external_frame(&external_frame("evt-1", "job completed"));
    state.panic_external_ack.store(true, Ordering::SeqCst);
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert!(
        state
            .stderr()
            .contains("external message acknowledge callback panicked"),
        "{}",
        state.stderr()
    );
}

#[test]
fn session_external_message_ack_failure_exits_nonzero() {
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("handled", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.push_external_frame(&external_frame("evt-1", "job completed"));
    state.fail_external_ack.store(true, Ordering::SeqCst);
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert!(
        state
            .stderr()
            .contains("external message acknowledge callback returned 1"),
        "{}",
        state.stderr()
    );
    assert_eq!(state.external_acks_snapshot(), vec!["evt-1"]);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn session_external_message_secrets_are_redacted_in_requests_and_output() {
    let (base_url, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("handled", "stop"))]);
    let token = "secret-token";
    let host_secret = "host-secret-value";
    let config_text = config_json(&base_url, token);
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let secrets_c = c_string(&json!([host_secret]).to_string());
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    let frame = json!({
        "id": "evt-host-secret-value",
        "source": "source-host-secret-value",
        "kind": "kind-host-secret-value",
        "text": "payload host-secret-value secret-token",
        "metadata": {"token": "host-secret-value", "nested": ["secret-token"]}
    })
    .to_string();
    state.push_external_frame(&frame);
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    options.redaction_secrets_json = secrets_c.as_ptr();
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    assert!(state.stdout().contains("handled"), "{}", state.stdout());
    assert!(!state.stdout().contains(host_secret));
    assert!(!state.stdout().contains(token));
    assert!(state.stderr().is_empty(), "{}", state.stderr());
    assert_eq!(
        state.external_acks_snapshot(),
        vec!["evt-host-secret-value"]
    );
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let body = requests[0].json().to_string();
    assert!(!body.contains(host_secret), "{body}");
    assert!(!body.contains(token), "{body}");
    assert!(body.contains("[REDACTED]"), "{body}");
    assert!(body.contains("synthetic_event"), "{body}");
}

#[test]
fn session_external_message_wake_callback_receives_a_descriptor() {
    let (base_url, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("handled", "stop"))]);
    let config_text = config_json(&base_url, "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.push_external_frame(&external_frame("evt-1", "job completed"));
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    options.external_message_wake = Some(session_external_wake_callback);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 0, "{error:?}");
    assert!(error.is_none());
    let fd = session_lock(&state.external_wake_fd).expect("wake descriptor");
    assert!(fd >= 0, "wake descriptor {fd}");
    assert_eq!(state.external_acks_snapshot(), vec!["evt-1"]);
}

#[test]
fn session_external_message_wake_requires_message_callbacks() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let prompt_c = c_string("show");
    let mut options = session_options_with(config_c.as_ptr(), tools_c.as_ptr());
    options.program_label = program_c.as_ptr();
    options.one_shot_prompt = prompt_c.as_ptr();
    options.external_message_wake = Some(session_external_wake_callback);
    let error = expect_session_error(&options, LIBHARNESS_STATUS_INVALID_ARGUMENT);
    assert_eq!(error["error"]["code"], "invalid_argument");
    let message = error["error"]["message"].as_str().expect("message");
    assert!(message.contains("external_message_wake"), "{message}");
    assert!(!error.to_string().contains("secret-token"));
}

#[test]
fn session_external_message_wake_callback_panic_is_contained() {
    let config_text = config_json("http://127.0.0.1:1", "secret-token");
    let config_c = c_string(&config_text);
    let tools_c = c_string("[]");
    let program_c = c_string("external-test");
    let io = session_io();
    let state = Box::new(SessionTestState::new());
    state.panic_external_wake.store(true, Ordering::SeqCst);
    let mut options =
        external_session_options(config_c.as_ptr(), tools_c.as_ptr(), program_c.as_ptr());
    options.io = &io;
    options.user_data = session_user_data(&state);
    options.external_message_wake = Some(session_external_wake_callback);
    let (status, exit_code, error) = run_session_call(&options);
    assert_eq!(status, LIBHARNESS_STATUS_OK, "{error:?}");
    assert_eq!(exit_code, 1, "{error:?}");
    assert!(error.is_none());
    assert!(
        state
            .stderr()
            .contains("external message wake callback panicked"),
        "{}",
        state.stderr()
    );
}
