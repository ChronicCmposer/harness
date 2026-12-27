use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

struct SharedWriter {
    buffer: Arc<Mutex<Vec<u8>>>,
}

impl Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.buffer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn run_request(request: SessionRequest) -> (u8, String, String) {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut input = MemoryInput::new("");
    let mut err = Vec::new();
    let code = run_session(
        request,
        &mut input,
        writer,
        &mut err,
        SessionOptions::new(Shutdown::new()),
    );
    let out = buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    (
        code,
        String::from_utf8(out).expect("utf8 stdout"),
        String::from_utf8(err).expect("utf8 stderr"),
    )
}

use framework::{
    BUILD_INFO_TOOL_DESCRIPTION, BUILD_INFO_TOOL_NAME, BuildInfo, BuildInfoTool, Tool,
    ToolRegistry, ToolResult, libharness_build_info, require_object, tool_definition,
};
use framework_core::CommonConfig;
use framework_session::input::MemoryInput;
use framework_session::session::{
    AllowAllPolicy, SessionOptions, SessionRequest, run_session,
};
use framework_session::signal::Shutdown;
use serde_json::{Value, json};

struct DummyBuildInfo;

impl Tool for DummyBuildInfo {
    fn name(&self) -> &str {
        "build_info"
    }

    fn description(&self) -> &str {
        "duplicate tool"
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        if let Err(result) = require_object(self.name(), arguments) {
            return result;
        }
        ToolResult::success("{}")
    }
}

fn parsed_output(tool: &BuildInfoTool) -> Value {
    let result = tool.execute(&json!({}));
    assert!(!result.is_error, "{}", result.content);
    serde_json::from_str(&result.content).expect("tool output JSON")
}

fn valid_build_info() -> BuildInfo {
    BuildInfo::parse_json(r#"{"version":"1.2.3","commit":"abc123"}"#).expect("valid build info")
}

fn config_for(base_url: &str) -> CommonConfig {
    CommonConfig::with_required(String::new(), format!("{base_url}/v1"))
        .validate()
        .expect("valid config")
}

fn sse_events(events: &[Value]) -> Vec<u8> {
    let mut body = String::new();
    for event in events {
        body.push_str(&format!("data: {event}\n\n"));
    }
    body.push_str("data: [DONE]\n\n");
    format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\n\r\n{}",
        body.len(),
        body
    )
    .into_bytes()
}

fn read_request(stream: &mut TcpStream) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut temp = [0u8; 1024];
    let header_end = loop {
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
        match stream.read(&mut temp) {
            Ok(0) | Err(_) => return buffer,
            Ok(read) => buffer.extend_from_slice(&temp[..read]),
        }
    };
    let head = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let expected = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap_or(0))
        })
        .unwrap_or(0);
    while buffer.len() < header_end + expected {
        match stream.read(&mut temp) {
            Ok(0) | Err(_) => break,
            Ok(read) => buffer.extend_from_slice(&temp[..read]),
        }
    }
    buffer
}

fn body_json(request: &[u8]) -> Value {
    let head_end = request
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("request header end")
        + 4;
    serde_json::from_slice(&request[head_end..]).expect("request body JSON")
}

fn spawn_server(replies: Vec<Vec<u8>>) -> (String, Arc<Mutex<Vec<Vec<u8>>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let captured_thread = Arc::clone(&captured);
    thread::spawn(move || {
        for reply in replies {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let request = read_request(&mut stream);
            captured_thread
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(request);
            let _ = stream.write_all(&reply);
            let _ = stream.flush();
            let _ = stream.shutdown(SocketShutdown::Write);
        }
    });
    (format!("http://{address}"), captured)
}

#[test]
fn tool_metadata_matches_contract() {
    let tool = BuildInfoTool::new(None);
    assert_eq!(tool.name(), BUILD_INFO_TOOL_NAME);
    assert_eq!(tool.name(), "build_info");
    assert_eq!(tool.description(), BUILD_INFO_TOOL_DESCRIPTION);
    assert_eq!(
        tool.description(),
        "Return build and configuration information for this harness."
    );
    assert_eq!(tool.parameters(), json!({"type": "object", "properties": {}}));
    assert!(tool.parallel_safe());
    assert_eq!(
        tool_definition(&tool),
        json!({
            "type": "function",
            "function": {
                "name": "build_info",
                "description": "Return build and configuration information for this harness.",
                "parameters": {"type": "object", "properties": {}}
            }
        })
    );
}

#[test]
fn output_includes_config_path_and_all_extra_value_types() {
    let info = BuildInfo::parse_json(
        r#"{
            "version": "1.2.3",
            "commit": "abc123",
            "text": "value",
            "count": 7,
            "ratio": 1.5,
            "enabled": true,
            "missing": null,
            "items": ["a", 2, false],
            "nested": {"inner": "ok", "number": 4}
        }"#,
    )
    .expect("valid build info")
    .with_config_path("/config/harness/config.json");
    let tool = BuildInfoTool::new(Some(info));
    assert_eq!(
        parsed_output(&tool),
        json!({
            "version": "1.2.3",
            "commit": "abc123",
            "configPath": "/config/harness/config.json",
            "libharness": libharness_build_info(),
            "text": "value",
            "count": 7,
            "ratio": 1.5,
            "enabled": true,
            "missing": null,
            "items": ["a", 2, false],
            "nested": {"inner": "ok", "number": 4}
        })
    );
}

#[test]
fn output_omits_config_path_when_absent_or_empty() {
    let tool = BuildInfoTool::new(Some(valid_build_info()));
    let output = parsed_output(&tool);
    assert!(output.get("configPath").is_none());
    assert_eq!(output["version"], "1.2.3");
    assert_eq!(output["commit"], "abc123");
    assert_eq!(output["libharness"], libharness_build_info());
    let object = output.as_object().expect("output object");
    assert_eq!(object.len(), 3);

    let empty_path = BuildInfoTool::new(Some(valid_build_info().with_config_path("")));
    assert!(parsed_output(&empty_path).get("configPath").is_none());
}

#[test]
fn output_without_build_info_contains_only_libharness() {
    let tool = BuildInfoTool::new(None);
    let output = parsed_output(&tool);
    let object = output.as_object().expect("output object");
    assert_eq!(object.len(), 1);
    assert_eq!(output["libharness"], libharness_build_info());
    let nested = output["libharness"].as_object().expect("libharness object");
    assert!(!nested["version"].as_str().expect("version").is_empty());
    assert!(!nested["commit"].as_str().expect("commit").is_empty());
}

#[test]
fn parse_json_rejects_invalid_input_with_stable_non_secret_errors() {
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
            r#""secret-token-value""#,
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
            r#"{"version":5,"commit":"abc123"}"#,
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
            r#"{"version":"1.2.3","commit":false}"#,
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
        let error = BuildInfo::parse_json(input).expect_err(input);
        assert_eq!(error.to_string(), expected);
        assert_eq!(error.message(), expected);
        assert!(!error.to_string().contains("secret-token-value"));
    }
}

#[test]
fn non_object_arguments_return_tool_error() {
    let tool = BuildInfoTool::new(None);
    for arguments in [json!([]), json!("text"), json!(3), json!(null)] {
        let result = tool.execute(&arguments);
        assert!(result.is_error);
        assert!(result.content.contains("build_info"));
        assert!(result.content.contains("arguments must be a JSON object"));
    }
}

#[test]
fn duplicate_build_info_registration_fails_session_setup() {
    let mut registry = ToolRegistry::new();
    registry
        .register(DummyBuildInfo)
        .expect("register duplicate tool");
    let config = config_for("http://127.0.0.1:1");
    let request = SessionRequest::new(config, registry, AllowAllPolicy, "", "test-host")
        .with_build_info(valid_build_info());
    let (code, out, err) = run_request(request);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(
        err.contains("test-host: register build_info tool: config error: tool 'build_info' is already registered"),
        "{err}"
    );
}

#[test]
fn session_registers_and_executes_build_info_tool() {
    let tool_call = json!({
        "choices": [{
            "index": 0,
            "delta": {
                "tool_calls": [{
                    "index": 0,
                    "id": "call_build_info",
                    "type": "function",
                    "function": {"name": "build_info", "arguments": "{}"}
                }]
            }
        }]
    });
    let tool_finish = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]});
    let text_delta = json!({"choices": [{"index": 0, "delta": {"content": "info complete"}}]});
    let text_finish = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
    let (base, captured) = spawn_server(vec![
        sse_events(&[tool_call, tool_finish]),
        sse_events(&[text_delta, text_finish]),
    ]);
    let info = BuildInfo::parse_json(
        &json!({"version": "1.2.3", "commit": "abc123", "host": "test-host"}).to_string(),
    )
    .expect("valid build info")
    .with_config_path("/config/test-host/config.json");
    let request = SessionRequest::new(
        config_for(&base),
        ToolRegistry::new(),
        AllowAllPolicy,
        "",
        "test-host",
    )
    .with_one_shot_prompt("get build info")
    .with_build_info(info);
    let (code, out, err) = run_request(request);
    assert_eq!(code, 0, "{err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("info complete"), "{out}");
    let requests = captured.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    assert_eq!(requests.len(), 2);
    let first = body_json(&requests[0]);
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
    let second = body_json(&requests[1]);
    let messages = second["messages"].as_array().expect("messages array");
    let tool_message = messages
        .iter()
        .find(|message| message["role"] == "tool")
        .expect("tool result message");
    let content: Value =
        serde_json::from_str(tool_message["content"].as_str().expect("tool content"))
            .expect("tool content JSON");
    assert_eq!(content["version"], "1.2.3");
    assert_eq!(content["commit"], "abc123");
    assert_eq!(content["configPath"], "/config/test-host/config.json");
    assert_eq!(content["host"], "test-host");
    assert_eq!(content["libharness"], libharness_build_info());
}
