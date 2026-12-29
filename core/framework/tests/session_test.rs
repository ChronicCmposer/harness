use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use framework::{
    ChatMessage, PromptInput, PromptTokenCounter, StepNotificationSource, SyntheticEvent, Tool,
    ToolDefinition, ToolRegistry, ToolResult, exact_prompt_counter_for_model, require_object,
};
use framework_core::CommonConfig;
use framework_session::editor::{Editor, Terminal};
use framework_session::input::{IdlePollResult, LineInput, MemoryInput, ReadOutcome};
use framework_session::redaction::{REDACTED, Redactor};
use framework_session::session::{
    AllowAllPolicy, EVENT_CONTEXT_PRUNED, EVENT_REASONING, EVENT_TEXT,
    EVENT_TOOL_CALL_FINISHED, EVENT_TOOL_CALL_STARTED, EVENT_TURN_FINISHED,
    ExternalMessageHandle, ExternalMessageProvider, ExternalNotificationSource, ObserverTee,
    SessionOptions, SessionRequest, run_session,
};
use framework_session::signal::{Shutdown, ShutdownState};
use framework_session::theme::{ColorProbe, StyleRole, Theme};
use serde_json::{Value, json};

static SESSION_LOCK: Mutex<()> = Mutex::new(());
const PROGRAM_LABEL: &str = "harness-cli";
const SHUTDOWN_NOTICE: &str =
    "harness-cli: shutting down gracefully (press Ctrl+C again to force exit)";
const INTERRUPT_NOTICE: &str = "harness-cli: input cancelled (press Ctrl+C again to exit)";

fn session_guard() -> MutexGuard<'static, ()> {
    SESSION_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct MockEcho;

impl Tool for MockEcho {
    fn name(&self) -> &str {
        "mock_echo"
    }

    fn description(&self) -> &str {
        "Return the supplied text as JSON."
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "text": {"type": "string"}
            }
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        if let Err(result) = require_object(self.name(), arguments) {
            return result;
        }
        let text = arguments
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("ok");
        ToolResult::success(json!({"echo": text}).to_string())
    }

    fn parallel_safe(&self) -> bool {
        false
    }
}

struct MockFail;

impl Tool for MockFail {
    fn name(&self) -> &str {
        "mock_fail"
    }

    fn description(&self) -> &str {
        "Return a tool error result."
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        if let Err(result) = require_object(self.name(), arguments) {
            return result;
        }
        ToolResult::error("mock tool failure")
    }

    fn parallel_safe(&self) -> bool {
        false
    }
}

fn mock_registry() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    registry.register(MockEcho).expect("register mock_echo");
    registry.register(MockFail).expect("register mock_fail");
    registry
}

fn mock_tool_definitions() -> Vec<ToolDefinition> {
    let registry = mock_registry();
    registry
        .names()
        .into_iter()
        .filter_map(|name| {
            let tool = registry.get(name)?;
            Some(ToolDefinition::new(
                tool.name(),
                tool.description(),
                tool.parameters(),
            ))
        })
        .collect()
}

#[derive(Clone, Default)]
struct TeeCollector {
    events: Arc<Mutex<Vec<(i32, Value)>>>,
}

impl TeeCollector {
    fn new() -> Self {
        Self::default()
    }

    fn events(&self) -> Vec<(i32, Value)> {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn of_type(&self, event_type: i32) -> Vec<Value> {
        self.events()
            .into_iter()
            .filter_map(|(kind, payload)| (kind == event_type).then_some(payload))
            .collect()
    }
}

impl ObserverTee for TeeCollector {
    fn on_event(&mut self, event_type: i32, payload: &Value) {
        self.events
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((event_type, payload.clone()));
    }
}

fn request_for(config: &CommonConfig) -> SessionRequest {
    SessionRequest::new(
        config.clone(),
        mock_registry(),
        AllowAllPolicy,
        "",
        PROGRAM_LABEL,
    )
}

fn request_with_label(config: &CommonConfig, program_label: &str) -> SessionRequest {
    SessionRequest::new(
        config.clone(),
        mock_registry(),
        AllowAllPolicy,
        "",
        program_label,
    )
}

fn one_shot_request(config: &CommonConfig, prompt: &str) -> SessionRequest {
    request_for(config).with_one_shot_prompt(prompt)
}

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
    trigger: Option<(Shutdown, bool)>,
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
            trigger: None,
        }
    }

    fn sse_raw(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: "200 OK",
            content_type: Some("text/event-stream"),
            body: body.into(),
            chunk_size: 24,
            trigger: None,
        }
    }

    fn status(status: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: Some("application/json"),
            body: body.into(),
            chunk_size: 24,
            trigger: None,
        }
    }

    fn triggering(mut self, shutdown: Shutdown) -> Self {
        self.trigger = Some((shutdown, false));
        self
    }

    fn forcing(mut self, shutdown: Shutdown) -> Self {
        self.trigger = Some((shutdown, true));
        self
    }

    fn write(&self, stream: &mut TcpStream) {
        if let Some((shutdown, force)) = &self.trigger {
            if *force {
                shutdown.request_force();
            } else {
                shutdown.trigger();
            }
            thread::sleep(Duration::from_millis(120));
        }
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

fn tool_reply() -> ResponseSpec {
    let arguments = json!({"text": "hello"}).to_string();
    let mut events = tool_call_events(&[
        ("call_echo", "mock_echo", &arguments),
        ("call_fail", "mock_fail", "{}"),
    ]);
    events.push(usage_event(10, 5));
    ResponseSpec::sse(events)
}

fn text_reply(content: &str, prompt_tokens: u64, completion_tokens: u64) -> ResponseSpec {
    let mut events = text_events(content, "stop");
    events.push(usage_event(prompt_tokens, completion_tokens));
    ResponseSpec::sse(events)
}

fn config_for(base_url: &str, token: &str) -> CommonConfig {
    CommonConfig::with_required(token.to_owned(), format!("{base_url}/v1"))
        .validate()
        .expect("valid config")
}

fn config_with_available(base_url: &str, available: usize) -> CommonConfig {
    let mut config = CommonConfig::with_required(String::new(), format!("{base_url}/v1"));
    config.context_window_tokens =
        available + config.reserved_output_tokens + config.safety_margin_tokens;
    config.validate().expect("valid config")
}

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

struct FailingWriter;

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(io::Error::other("disk full"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct PromptingInput {
    line: Option<String>,
}

impl PromptingInput {
    fn new(line: &str) -> Self {
        Self {
            line: Some(line.to_owned()),
        }
    }
}

impl LineInput for PromptingInput {
    fn read_line(&mut self, _shutdown: &framework_core::CancellationToken, _secret: bool) -> ReadOutcome {
        match self.line.take() {
            Some(line) => ReadOutcome::Line(line),
            None => ReadOutcome::Eof,
        }
    }

    fn renders_prompt(&self) -> bool {
        true
    }
}

fn run_request<R: LineInput + ?Sized>(
    request: SessionRequest,
    input: &mut R,
    options: SessionOptions,
) -> (u8, String, String) {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = Vec::new();
    let code = run_session(request, input, writer, &mut err, options);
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

fn run_harness(
    config: CommonConfig,
    input_text: &str,
    shutdown: Shutdown,
) -> (u8, String, String) {
    let mut input = MemoryInput::new(input_text);
    run_request(
        request_for(&config),
        &mut input,
        SessionOptions::new(shutdown),
    )
}

fn run_one_shot(
    config: CommonConfig,
    prompt: &str,
    input_text: &str,
    shutdown: Shutdown,
) -> (u8, String, String) {
    let mut input = MemoryInput::new(input_text);
    run_request(
        one_shot_request(&config, prompt),
        &mut input,
        SessionOptions::new(shutdown),
    )
}

fn count_prompt_tokens(
    counter: &dyn PromptTokenCounter,
    messages: Vec<ChatMessage>,
    tools: &[ToolDefinition],
) -> usize {
    let input = PromptInput::new(messages).with_tools(tools.to_vec());
    counter.count_prompt_tokens(&input).expect("prompt tokens")
}

enum InputStep {
    Bytes(Vec<u8>),
    Eof,
    Timeout,
}

struct FakeState {
    input: VecDeque<InputStep>,
    output: Vec<u8>,
    entered: usize,
    left: usize,
    width: usize,
}

#[derive(Clone)]
struct FakeTerminal {
    state: Rc<RefCell<FakeState>>,
}

impl FakeTerminal {
    fn new(steps: Vec<InputStep>, width: usize) -> (Self, Rc<RefCell<FakeState>>) {
        let state = Rc::new(RefCell::new(FakeState {
            input: steps.into(),
            output: Vec::new(),
            entered: 0,
            left: 0,
            width,
        }));
        (Self { state: state.clone() }, state)
    }
}

impl Terminal for FakeTerminal {
    fn enter(&mut self) -> io::Result<()> {
        self.state.borrow_mut().entered += 1;
        Ok(())
    }

    fn leave(&mut self) -> io::Result<()> {
        self.state.borrow_mut().left += 1;
        Ok(())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.state.borrow_mut().output.extend_from_slice(bytes);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn width(&mut self) -> usize {
        self.state.borrow().width
    }

    fn poll(&mut self, _timeout_ms: i32) -> io::Result<bool> {
        let mut state = self.state.borrow_mut();
        if matches!(state.input.front(), Some(InputStep::Timeout)) {
            state.input.pop_front();
            return Ok(false);
        }
        Ok(!state.input.is_empty())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let step = self.state.borrow_mut().input.pop_front().expect("read step");
        match step {
            InputStep::Bytes(data) => {
                let count = data.len().min(buf.len());
                buf[..count].copy_from_slice(&data[..count]);
                if count < data.len() {
                    self.state
                        .borrow_mut()
                        .input
                        .push_front(InputStep::Bytes(data[count..].to_vec()));
                }
                Ok(count)
            }
            InputStep::Eof => Ok(0),
            InputStep::Timeout => Ok(0),
        }
    }
}

fn run_editor_session(
    config: CommonConfig,
    bytes_per_turn: Vec<Vec<u8>>,
    options: SessionOptions,
) -> (u8, String, String, Rc<RefCell<FakeState>>) {
    let mut steps: Vec<InputStep> = bytes_per_turn.into_iter().map(InputStep::Bytes).collect();
    steps.push(InputStep::Eof);
    let request = request_for(&config);
    run_editor_session_request(config, request, steps, options)
}

fn run_editor_session_request(
    config: CommonConfig,
    request: SessionRequest,
    steps: Vec<InputStep>,
    options: SessionOptions,
) -> (u8, String, String, Rc<RefCell<FakeState>>) {
    let theme =
        Theme::from_config(&config, options.stdout_is_tty).expect("theme");
    let (terminal, terminal_state) = FakeTerminal::new(steps, 40);
    let err_buffer = Arc::new(Mutex::new(Vec::new()));
    let editor_errors = SharedWriter {
        buffer: Arc::clone(&err_buffer),
    };
    let mut editor = Editor::with_error_writer(terminal, theme, Box::new(editor_errors))
        .with_program_label(PROGRAM_LABEL);
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = SharedWriter {
        buffer: Arc::clone(&err_buffer),
    };
    let code = run_session(request, &mut editor, writer, &mut err, options);
    let out = buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let err = err_buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    (
        code,
        String::from_utf8(out).expect("utf8 stdout"),
        String::from_utf8(err).expect("utf8 stderr"),
        terminal_state,
    )
}

#[test]
fn text_only_turn_renders_streaming_stats_and_summary() {
    let _guard = session_guard();
    let mut events = text_events("hello from the model", "stop");
    events.push(usage_event(12, 3));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(events)]);
    let config = config_for(&base, "secret-token");

    let (code, out, err) = run_harness(config, "\n   \nhi\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[I]> "));
    assert!(out.contains("hello from the model"));
    assert!(out.contains("[stats] assistant step=1"));
    assert!(out.contains("in=12 cached=0 uncached=12 out=3 reasoning=0 total=15"));
    assert!(out.contains("finish=stop"));
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    assert!(out.contains("in=12 cached=0 uncached=12 out=3 reasoning=0 total=15"));
    assert!(out.contains("[stats] tools none"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert!(requests[0].head.starts_with("POST /v1/chat/completions HTTP/1.1"));
    assert!(requests[0].head.contains("Authorization: Bearer secret-token"));
    let body = requests[0].json();
    assert_eq!(body["model"], "minicpm5-2b");
    assert_eq!(body["stream"], true);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"], "hi");
    let mut names: Vec<&str> = body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| tool["function"]["name"].as_str().expect("tool name"))
        .collect();
    names.sort();
    assert_eq!(names, vec!["mock_echo", "mock_fail"]);
    let mock_fail = body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["function"]["name"] == "mock_fail")
        .expect("mock_fail definition");
    assert_eq!(
        mock_fail["function"]["parameters"],
        json!({"type": "object", "properties": {}})
    );
}

#[test]
fn blank_submissions_do_not_contact_the_server() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("never", "stop"))]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "\n   \n\t\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
    assert!(captured.lock().expect("captured lock").is_empty());
}

#[test]
fn mock_tool_roundtrip_renders_result_and_continues_turn() {
    let _guard = session_guard();
    let arguments = json!({"text": "hello tool"}).to_string();
    let mut first_events = tool_call_events(&[("call_echo", "mock_echo", &arguments)]);
    first_events.push(usage_event(10, 5));
    let mut second_events = text_events("the tool replied", "stop");
    second_events.push(usage_event(20, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "compute\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[mock_echo]"));
    assert!(out.contains("\"echo\":\"hello tool\""));
    assert!(out.contains("the tool replied"));
    assert!(out.contains("[stats] tool step=2 mock_echo"));
    assert!(out.contains(" ok"));
    assert!(out.contains("tools mock_echo x1"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second = requests[1].json();
    let messages = second["messages"].as_array().expect("messages");
    let roles: Vec<&str> = messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool"]);
    assert_eq!(messages[1]["tool_calls"][0]["id"], "call_echo");
    assert_eq!(messages[2]["tool_call_id"], "call_echo");
    let tool_content = messages[2]["content"].as_str().expect("tool content");
    let envelope: Value = serde_json::from_str(tool_content).expect("mock tool envelope");
    assert_eq!(envelope["echo"], "hello tool");
}

#[test]
fn multiple_tool_rounds_handle_sequential_tools() {
    let _guard = session_guard();
    let arguments = json!({"text": "two"}).to_string();
    let mut first_events = tool_call_events(&[("call_echo", "mock_echo", &arguments)]);
    first_events.push(usage_event(7, 2));
    let mut second_events = tool_call_events(&[("call_fail", "mock_fail", "{}")]);
    second_events.push(usage_event(15, 3));
    let mut third_events = text_events("all done", "stop");
    third_events.push(usage_event(25, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
        ResponseSpec::sse(third_events),
    ]);
    let mut config = config_for(&base, "");
    config.system_prompt = "You are a test harness.".to_owned();
    config.max_tool_rounds = 4;

    let (code, out, err) = run_harness(config, "do both\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[mock_echo]"));
    assert!(out.contains("[mock_fail]"));
    assert!(out.contains("all done"));
    assert!(out.contains("assistant_steps=3 tool_calls=2"));
    assert!(out.contains("mock_echo x1"));
    assert!(out.contains("mock_fail x1"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].json()["messages"][0]["role"], "system");
    assert_eq!(
        requests[0].json()["messages"][0]["content"],
        "You are a test harness."
    );
    let last = requests[2].json();
    let roles: Vec<&str> = last["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(
        roles,
        vec!["system", "user", "assistant", "tool", "assistant", "tool"]
    );
}

#[test]
fn tool_argument_and_tool_errors_render_and_continue_turn() {
    let _guard = session_guard();
    let malformed = tool_call_events(&[("call_bad", "mock_echo", "{not-json")]);
    let failing = tool_call_events(&[("call_fail", "mock_fail", "{}")]);
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(malformed),
        ResponseSpec::sse(failing),
        ResponseSpec::sse(text_events("recovered after tool errors", "stop")),
    ]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "bad args\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(!err.contains("context error"));
    assert!(!err.contains("arguments are not valid JSON"));
    assert!(out.contains("invalid JSON arguments"));
    assert!(out.contains("mock tool failure"));
    assert!(out.contains("recovered after tool errors"));
    assert!(out.contains("turns=1"));
    assert!(out.contains("tool_calls=2"));
    assert!(
        out.lines()
            .any(|line| line.starts_with("[stats] tool step=") && line.ends_with(" error"))
    );

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].json()["messages"][0]["content"], "bad args");
    let second = requests[1].json();
    assert_eq!(
        second["messages"][1]["tool_calls"][0]["function"]["arguments"],
        "{}"
    );
    assert!(
        second["messages"][2]["content"]
            .as_str()
            .expect("tool content")
            .contains("invalid JSON arguments")
    );
    let third = requests[2].json();
    let roles: Vec<&str> = third["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool", "assistant", "tool"]);
}

#[test]
fn http_and_protocol_errors_print_stderr_and_continue_repl() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![
        ResponseSpec::status("500 Internal Server Error", r#"{"error":"super-secret-token"}"#),
        ResponseSpec::sse(text_events("after http error", "stop")),
        ResponseSpec::sse_raw("data: {not-json}\n\n"),
        ResponseSpec::sse(text_events("after protocol error", "stop")),
    ]);
    let config = config_for(&base, "super-secret-token");

    let (code, out, err) = run_harness(
        config,
        "first\nsecond\nthird\nfourth\n",
        Shutdown::new(),
    );

    assert_eq!(code, 0);
    assert!(err.contains("HTTP 500"));
    assert!(!err.contains("super-secret-token"));
    assert!(err.contains("***"));
    assert!(err.contains("protocol error"));
    assert!(out.contains("after http error"));
    assert!(out.contains("after protocol error"));
    assert!(out.contains("turns=2 assistant_steps=2 tool_calls=0"));
    assert_eq!(captured.lock().expect("captured lock").len(), 4);
}

#[test]
fn context_error_prints_stderr_and_continues_repl() {
    let _guard = session_guard();
    let tools = mock_tool_definitions();
    let counter = exact_prompt_counter_for_model("minicpm5-2b")
        .expect("counter result")
        .expect("exact counter");
    let short_tokens = count_prompt_tokens(
        counter.as_ref(),
        vec![ChatMessage::user("short")],
        &tools,
    );
    let available = short_tokens + 2;
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("fits", "stop"))]);
    let config = config_with_available(&base, available);

    let long = "x".repeat(4000);
    let input = format!("{long}\nshort\n");
    let (code, out, err) = run_harness(config, &input, Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.contains("context error"));
    assert!(err.contains("only"));
    assert!(out.contains("fits"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn pruning_and_session_stats_are_rendered() {
    let _guard = session_guard();
    let tools = mock_tool_definitions();
    let counter = exact_prompt_counter_for_model("minicpm5-2b")
        .expect("counter result")
        .expect("exact counter");
    let first_messages = vec![ChatMessage::user("first question")];
    let full_second_messages = vec![
        ChatMessage::user("first question"),
        ChatMessage::assistant("first answer", None, Vec::new()),
        ChatMessage::user("second question"),
    ];
    let newest_messages = vec![ChatMessage::user("second question")];
    let first_tokens = count_prompt_tokens(counter.as_ref(), first_messages, &tools);
    let full_second_tokens =
        count_prompt_tokens(counter.as_ref(), full_second_messages, &tools);
    let newest_tokens = count_prompt_tokens(counter.as_ref(), newest_messages, &tools);
    assert!(full_second_tokens > first_tokens);
    let available = first_tokens + (full_second_tokens - first_tokens) / 2;
    assert!(available >= first_tokens);
    assert!(available < full_second_tokens);
    assert!(available >= newest_tokens);
    let omitted_tokens = full_second_tokens - newest_tokens;

    let mut first_events = text_events("first answer", "stop");
    first_events.push(usage_event(11, 4));
    let mut second_events = text_events("second answer", "stop");
    second_events.push(usage_event(22, 6));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_with_available(&base, available);

    let (code, out, err) = run_harness(
        config,
        "first question\nsecond question\n",
        Shutdown::new(),
    );

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains(&format!(
        "[stats] context pruned omitted_turns=1 omitted_tokens={omitted_tokens}"
    )));
    assert!(out.contains("first answer"));
    assert!(out.contains("second answer"));
    assert!(out.contains("turns=2 assistant_steps=2 tool_calls=0"));
    assert!(out.contains("total=43"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second = requests[1].json();
    let messages = second["messages"].as_array().expect("messages");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["content"], "second question");
}

#[test]
fn empty_api_token_omits_authorization_header() {
    let _guard = session_guard();
    let (empty_base, empty_captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("empty ok", "stop"))]);
    let empty_config = config_for(&empty_base, "");
    let (code, out, err) = run_harness(empty_config, "hi\n", Shutdown::new());
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("empty ok"));
    let empty_requests = empty_captured.lock().expect("captured lock");
    assert_eq!(empty_requests.len(), 1);
    assert!(!empty_requests[0].head.to_ascii_lowercase().contains("authorization"));
    drop(empty_requests);

    let (token_base, token_captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("token ok", "stop"))]);
    let token_config = config_for(&token_base, "secret-token");
    let (code, out, err) = run_harness(token_config, "hi\n", Shutdown::new());
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("token ok"));
    let token_requests = token_captured.lock().expect("captured lock");
    assert_eq!(token_requests.len(), 1);
    assert!(token_requests[0].head.contains("Authorization: Bearer secret-token"));
}

#[test]
fn graceful_shutdown_exits_zero_with_summary() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");
    let shutdown = Shutdown::new();
    assert_eq!(shutdown.trigger(), ShutdownState::ShuttingDown);

    let (code, out, err) = run_harness(config, "ignored\n", shutdown);

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
}

#[test]
fn shutdown_notice_uses_session_program_label() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).triggering(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");
    let mut input = MemoryInput::new("ignored\n");
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = Vec::new();

    let code = run_session(
        request_with_label(&config, "hue-harness"),
        &mut input,
        writer,
        &mut err,
        SessionOptions::new(shutdown),
    );

    assert_eq!(code, 0);
    assert_eq!(
        String::from_utf8(err).expect("utf8 stderr"),
        "hue-harness: shutting down gracefully (press Ctrl+C again to force exit)\n"
    );
    let out = buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let out = String::from_utf8(out).expect("utf8 stdout");
    assert!(out.contains("[stats] summary"));
    assert!(!out.contains("late"));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn force_shutdown_exits_130_without_summary() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");
    let shutdown = Shutdown::new();
    shutdown.request_force();

    let (code, out, err) = run_harness(config, "ignored\n", shutdown);

    assert_eq!(code, 130);
    assert!(out.is_empty());
    assert!(err.is_empty(), "{err}");
}

#[test]
fn in_flight_turn_cancels_and_exits_zero_with_summary() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).triggering(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "cancel me\n", shutdown);

    assert_eq!(code, 0);
    assert_eq!(err, format!("{SHUTDOWN_NOTICE}\n"));
    assert!(out.contains("[stats] summary"));
    assert!(!out.contains("late"));
    assert!(!out.contains(SHUTDOWN_NOTICE));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn themed_editor_streams_tools_visual_search_and_history() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![
        tool_reply(),
        text_reply("computed both tools", 20, 4),
        text_reply("second editor reply", 30, 5),
        text_reply("history editor reply", 40, 6),
    ]);
    let config_json = json!({
        "apiToken": "",
        "baseUrl": format!("{base}/v1"),
        "agentResponseColor": "#00ff00",
        "thinkingTextColor": "#0000ff",
        "toolCallColor": "#ff00ff",
        "notificationColor": "#00ffff",
    })
    .to_string();
    let config = CommonConfig::parse_json(&config_json).expect("parse config");
    let theme = Theme::from_config(&config, true).expect("theme");

    let bytes_per_turn = vec![
        b"line one\x1b[13;2uline two\r".to_vec(),
        b"alpha beta gamma\x1b[27u/beta\rved\r".to_vec(),
        b"\x1b[A\r".to_vec(),
    ];
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) =
        run_editor_session(config, bytes_per_turn, options);

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains(&theme.style(StyleRole::AgentResponse, "computed both tools")));
    assert!(out.contains(&theme.style(StyleRole::ToolCall, "[mock_fail]")));
    assert!(out.contains("\"echo\":\"hello\""));
    assert!(out.contains("mock tool failure"));
    assert!(out.contains("computed both tools"));
    assert!(out.contains("second editor reply"));
    assert!(out.contains("history editor reply"));
    assert!(out.contains("turns=3 assistant_steps=4 tool_calls=2"));
    assert!(out.contains("mock_echo x1"));
    assert!(out.contains("mock_fail x1"));

    let state = terminal_state.borrow();
    let terminal = String::from_utf8(state.output.clone()).expect("utf8 terminal");
    assert!(terminal.contains("[I]> "));
    assert!(terminal.contains("[N]> "));
    assert!(terminal.contains("[V]> "));
    assert!(terminal.contains("\x1b[7mbeta\x1b[27m"));
    assert_eq!(state.entered, 4);
    assert_eq!(state.left, 4);
    drop(state);

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 4);
    for request in requests.iter() {
        assert!(!request.head.to_ascii_lowercase().contains("authorization"));
    }
    assert_eq!(
        requests[0].json()["messages"][0]["content"],
        "line one\nline two"
    );
    let tool_round = requests[1].json();
    let roles: Vec<&str> = tool_round["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool", "tool"]);
    assert_eq!(requests[2].json()["messages"][5]["content"], "alpha  gamma");
    assert_eq!(requests[3].json()["messages"][7]["content"], "alpha  gamma");
}

#[test]
fn tight_budget_prunes_context() {
    let _guard = session_guard();
    let tools = mock_tool_definitions();
    let counter = exact_prompt_counter_for_model("minicpm5-2b")
        .expect("counter result")
        .expect("exact counter");
    let first_messages = vec![ChatMessage::user("first question")];
    let full_second_messages = vec![
        ChatMessage::user("first question"),
        ChatMessage::assistant("first answer", None, Vec::new()),
        ChatMessage::user("second question"),
    ];
    let newest_messages = vec![ChatMessage::user("second question")];
    let first_tokens = count_prompt_tokens(counter.as_ref(), first_messages, &tools);
    let full_second_tokens =
        count_prompt_tokens(counter.as_ref(), full_second_messages, &tools);
    let newest_tokens = count_prompt_tokens(counter.as_ref(), newest_messages, &tools);
    let available = first_tokens + (full_second_tokens - first_tokens) / 2;
    assert!(full_second_tokens > available && available >= newest_tokens);
    let omitted_tokens = full_second_tokens - newest_tokens;

    let (base, captured) = spawn_server(vec![
        text_reply("first answer", 11, 4),
        text_reply("second answer", 22, 6),
    ]);
    let config = config_with_available(&base, available);

    let (code, out, err) = run_harness(
        config,
        "first question\nsecond question\n",
        Shutdown::new(),
    );

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains(&format!(
        "[stats] context pruned omitted_turns=1 omitted_tokens={omitted_tokens}"
    )));
    assert!(out.contains("first answer"));
    assert!(out.contains("second answer"));
    assert!(out.contains("turns=2 assistant_steps=2 tool_calls=0"));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(second_messages.len(), 1);
    assert_eq!(second_messages[0]["content"], "second question");
}

#[test]
fn ctrl_c_in_editor_prints_summary_and_exits_zero_and_force_exits_130() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");

    let (code, out, err, terminal_state) = run_editor_session(
        config.clone(),
        vec![b"draft\x03\x03".to_vec()],
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert_eq!(err, format!("{INTERRUPT_NOTICE}\n"));
    assert_eq!(err.lines().count(), 1);
    assert!(!err.contains(SHUTDOWN_NOTICE));
    assert!(out.contains("[stats] summary"));
    assert!(!out.contains(SHUTDOWN_NOTICE));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 1);
    assert_eq!(state.left, 1);
    drop(state);

    let shutdown = Shutdown::new();
    shutdown.request_force();
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut input = MemoryInput::new("ignored\n");
    let mut err = Vec::new();
    let code = run_session(
        request_for(&config),
        &mut input,
        writer,
        &mut err,
        SessionOptions::new(shutdown),
    );
    let out = buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert_eq!(code, 130);
    assert!(out.is_empty());
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
}

#[test]
fn prompt_ctrl_c_first_press_keeps_session_alive_and_resets_on_key_and_turn() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![
        text_reply("after reset", 5, 2),
        text_reply("second reply", 6, 2),
    ]);
    let config = config_for(&base, "");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) = run_editor_session(
        config,
        vec![
            b"draft\x03x\x03hi\r".to_vec(),
            b"draft\x03\x03".to_vec(),
        ],
        options,
    );
    assert_eq!(code, 0);
    assert_eq!(
        err,
        format!("{INTERRUPT_NOTICE}\n{INTERRUPT_NOTICE}\n{INTERRUPT_NOTICE}\n")
    );
    assert!(!err.contains(SHUTDOWN_NOTICE));
    assert!(out.contains("after reset"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 2);
    assert_eq!(state.left, 2);
    drop(state);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].json()["messages"][0]["content"], "hi");
}

#[test]
fn prompt_ctrl_c_resets_armed_state_after_completed_turn() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![text_reply("first reply", 5, 2)]);
    let config = config_for(&base, "");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) = run_editor_session(
        config,
        vec![b"hi\r".to_vec(), b"draft\x03\x03".to_vec()],
        options,
    );
    assert_eq!(code, 0);
    assert_eq!(err, format!("{INTERRUPT_NOTICE}\n"));
    assert!(out.contains("first reply"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 2);
    assert_eq!(state.left, 2);
    drop(state);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].json()["messages"][0]["content"], "hi");
}

#[test]
fn ctrl_d_on_empty_editor_buffer_exits_gracefully_with_summary() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) =
        run_editor_session(config, vec![b"\x04".to_vec()], options);
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 1);
    assert_eq!(state.left, 1);
}

#[test]
fn slash_exit_command_exits_zero_with_zero_turn_summary() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("never", "stop"))]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "  /exit  \nignored\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
    assert!(captured.lock().expect("captured lock").is_empty());
}

#[test]
fn slash_quit_command_prints_turn_aware_summary_and_stops_reading() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![text_reply("reply before quit", 5, 2)]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "hi\n/quit\nnever\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("reply before quit"));
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].json()["messages"][0]["content"], "hi");
}

#[test]
fn slash_clear_on_non_tty_continues_without_turn_stats_or_history_side_effects() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![text_reply("after clear", 5, 2)]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "  /clear  \nhi\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains('\x1b'));
    assert!(out.contains("after clear"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].json()["messages"][0]["content"], "hi");
}

#[test]
fn slash_clear_alone_prints_zero_turn_summary_without_contacting_server() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("never", "stop"))]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "/clear\n\t/clear\t\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains('\x1b'));
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
    assert!(captured.lock().expect("captured lock").is_empty());
}

#[test]
fn unknown_slash_lines_reach_the_model_verbatim() {
    let _guard = session_guard();
    let lines = [
        "/help",
        "/exit now",
        "/clear extra",
        "/EXIT",
        "/quit!",
        "  /help  ",
    ];
    let replies: Vec<ResponseSpec> = lines
        .iter()
        .enumerate()
        .map(|(index, _)| text_reply(&format!("reply {index}"), 5, 2))
        .collect();
    let (base, captured) = spawn_server(replies);
    let config = config_for(&base, "");
    let input = format!("{}\n", lines.join("\n"));

    let (code, out, err) = run_harness(config, &input, Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("turns=6 assistant_steps=6 tool_calls=0"));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), lines.len());
    for (index, line) in lines.iter().enumerate() {
        let body = requests[index].json();
        let messages = body["messages"].as_array().expect("messages");
        let last_user = messages
            .iter()
            .rev()
            .find(|message| message["role"] == "user")
            .expect("user message");
        assert_eq!(last_user["content"], *line);
    }
}

#[test]
fn editor_slash_clear_clears_screen_and_continues_without_turn_side_effects() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![text_reply("after tty clear", 5, 2)]);
    let config = config_for(&base, "");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) = run_editor_session(
        config,
        vec![b"/clear\r".to_vec(), b"hi\r".to_vec()],
        options,
    );

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("after tty clear"));
    assert!(out.contains("turns=1 assistant_steps=1 tool_calls=0"));
    let state = terminal_state.borrow();
    let terminal = String::from_utf8(state.output.clone()).expect("utf8 terminal");
    assert!(terminal.contains("\x1b[2J\x1b[H"));
    assert_eq!(state.entered, 3);
    assert_eq!(state.left, 3);
    drop(state);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].json()["messages"][0]["content"], "hi");
}

#[test]
fn editor_slash_exit_prints_summary_and_exits_zero() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) =
        run_editor_session(config, vec![b"/exit\r".to_vec()], options);

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 1);
    assert_eq!(state.left, 1);
}

#[test]
fn graceful_shutdown_notice_preserves_tty_framing_and_terminal_state() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).triggering(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");
    let mut options = SessionOptions::new(shutdown);
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) =
        run_editor_session(config, vec![b"hi\r".to_vec()], options);

    assert_eq!(code, 0);
    assert_eq!(err, format!("{SHUTDOWN_NOTICE}\n"));
    assert_eq!(err.lines().count(), 1);
    assert!(!out.contains(SHUTDOWN_NOTICE));
    assert!(!out.contains("late"));
    assert!(out.contains("[stats] summary"));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 1);
    assert_eq!(state.left, 1);
    let terminal = String::from_utf8(state.output.clone()).expect("utf8 terminal");
    assert!(terminal.contains("[I]> "));
    drop(state);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn force_shutdown_during_live_turn_exits_130_without_summary_or_notice() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).forcing(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");
    let mut options = SessionOptions::new(shutdown);
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) =
        run_editor_session(config, vec![b"cancel now\r".to_vec()], options);

    assert_eq!(code, 130);
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains("[stats]"));
    assert!(!out.contains("late"));
    assert!(!out.contains(SHUTDOWN_NOTICE));
    let state = terminal_state.borrow();
    assert_eq!(state.entered, 1);
    assert_eq!(state.left, 1);
    drop(state);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn one_shot_prompt_renders_per_step_stats_without_prompt_or_summary() {
    let _guard = session_guard();
    let mut events = text_events("one shot reply", "stop");
    events.push(usage_event(9, 4));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(events)]);
    let config = config_for(&base, "");

    let (code, out, err) = run_one_shot(
        config,
        "hello one shot",
        "ignored\n/exit\nnever\n",
        Shutdown::new(),
    );

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains("[I]> "));
    assert!(out.contains("one shot reply"));
    assert!(out.contains("[stats] assistant step=1"));
    assert!(out.contains("in=9 cached=0 uncached=9 out=4 reasoning=0 total=13"));
    assert!(!out.contains("[stats] summary"));
    assert!(!out.contains("turns="));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].json()["messages"][0]["content"],
        "hello one shot"
    );
}

#[test]
fn one_shot_tool_round_renders_tool_stats_without_summary() {
    let _guard = session_guard();
    let arguments = json!({"text": "tool one"}).to_string();
    let mut first_events = tool_call_events(&[("call_echo", "mock_echo", &arguments)]);
    first_events.push(usage_event(10, 5));
    let mut second_events = text_events("tool done", "stop");
    second_events.push(usage_event(20, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_for(&base, "");

    let (code, out, err) = run_one_shot(config, "use tool", "", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[mock_echo]"));
    assert!(out.contains("\"echo\":\"tool one\""));
    assert!(out.contains("tool done"));
    assert!(out.contains("[stats] tool step=2 mock_echo"));
    assert!(!out.contains("[stats] summary"));
    assert!(!out.contains("tools mock_echo x1"));
    assert_eq!(captured.lock().expect("captured lock").len(), 2);
}

#[test]
fn one_shot_prompt_skips_editor_even_on_tty() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events(
        "tty one shot",
        "stop",
    ))]);
    let config = config_for(&base, "");
    let theme = Theme::from_config(&config, true).expect("theme");
    let (terminal, terminal_state) = FakeTerminal::new(Vec::new(), 40);
    let mut editor =
        Editor::with_error_writer(terminal, theme.clone(), Box::new(Vec::<u8>::new()));
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = Vec::new();
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let code = run_session(
        one_shot_request(&config, "hello tty"),
        &mut editor,
        writer,
        &mut err,
        options,
    );
    let out = buffer
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let out = String::from_utf8(out).expect("utf8 stdout");

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    assert!(out.contains(&theme.style(StyleRole::AgentResponse, "tty one shot")));
    assert!(!out.contains("[I]> "));
    assert!(!out.contains("[stats] summary"));
    assert_eq!(terminal_state.borrow().entered, 0);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn one_shot_turn_error_exits_nonzero_without_summary() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::status(
        "500 Internal Server Error",
        r#"{"error":"super-secret-token"}"#,
    )]);
    let config = config_for(&base, "super-secret-token");

    let (code, out, err) = run_one_shot(config, "fail", "", Shutdown::new());

    assert_eq!(code, 1);
    assert!(err.contains("HTTP 500"), "{err}");
    assert!(!err.contains("super-secret-token"));
    assert!(err.contains("***"));
    assert!(!out.contains("[stats] summary"));
    assert!(!out.contains("turns="));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn one_shot_graceful_shutdown_exits_zero_with_notice_and_no_summary() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).triggering(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");

    let (code, out, err) = run_one_shot(config, "cancel me", "", shutdown);

    assert_eq!(code, 0);
    assert_eq!(err, format!("{SHUTDOWN_NOTICE}\n"));
    assert!(!out.contains("late"));
    assert!(!out.contains("[stats] summary"));
    assert!(!out.contains("turns="));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn one_shot_force_shutdown_exits_130_without_summary() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).forcing(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");

    let (code, out, err) = run_one_shot(config, "cancel now", "", shutdown);

    assert_eq!(code, 130);
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains("[stats]"));
    assert!(!out.contains("late"));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn one_shot_empty_prompt_is_rejected() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");

    for prompt in ["", "   "] {
        let (code, out, err) = run_one_shot(config.clone(), prompt, "", Shutdown::new());
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert_eq!(err, "harness-cli: prompt must not be empty\n");
    }
}

#[test]
fn empty_program_label_is_rejected() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");
    let mut input = MemoryInput::new("hi\n");
    let (code, out, err) = run_request(
        request_with_label(&config, "  "),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert_eq!(err, "program label must not be empty\n");
}

#[test]
fn invalid_common_config_is_rejected_before_runtime_start() {
    let _guard = session_guard();
    let mut config = config_for("http://127.0.0.1:1", "");
    config.text_color = "#12345".to_owned();
    let mut input = MemoryInput::new("hi\n");
    let (code, out, err) = run_request(
        request_for(&config),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert_eq!(err, "harness-cli: invalid config: textColor must be #RRGGBB\n");
}

#[test]
fn terminal_color_check_failure_is_reported_before_runtime_start() {
    let _guard = session_guard();
    let config = config_for("http://127.0.0.1:1", "");
    let mut input = MemoryInput::new("hi\n");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("dumb".to_owned());
    options.color_probe = ColorProbe::Fixed(None);
    let (code, out, err) = run_request(request_for(&config), &mut input, options);

    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert_eq!(
        err,
        "harness-cli: terminal does not support 256 colors (TERM=\"dumb\")\n"
    );
}

#[test]
fn initial_context_is_sent_before_user_message() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("ok", "stop"))]);
    let mut config = config_for(&base, "");
    config.system_prompt = "You are helpful.".to_owned();
    let request = SessionRequest::new(
        config,
        mock_registry(),
        AllowAllPolicy,
        "startup context",
        PROGRAM_LABEL,
    );
    let mut input = MemoryInput::new("hi\n");

    let (code, _out, err) = run_request(
        request,
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 0, "{err}");
    assert!(err.is_empty(), "{err}");
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "You are helpful.");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(messages[1]["content"], "startup context");
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"], "hi");
}

#[test]
fn initial_context_overflow_reports_setup_failure() {
    let _guard = session_guard();
    let config = config_with_available("http://127.0.0.1:1", 5);
    let request = SessionRequest::new(
        config,
        mock_registry(),
        AllowAllPolicy,
        "x".repeat(4000),
        PROGRAM_LABEL,
    );
    let mut input = MemoryInput::new("hi\n");

    let (code, out, err) = run_request(
        request,
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(
        err.starts_with("harness-cli: assemble agent: config error:"),
        "{err}"
    );
    assert!(err.contains("initial context"), "{err}");
}

#[test]
fn write_error_is_reported_and_exits_nonzero() {
    let _guard = session_guard();
    let (base, _captured) = spawn_server(vec![ResponseSpec::sse(text_events("lost", "stop"))]);
    let config = config_for(&base, "");
    let mut input = PromptingInput::new("hi");
    let mut err = Vec::new();

    let code = run_session(
        request_for(&config),
        &mut input,
        FailingWriter,
        &mut err,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 1);
    assert_eq!(
        String::from_utf8(err).expect("utf8 stderr"),
        "harness-cli: write output: disk full\n"
    );
}

#[test]
fn streaming_text_and_reasoning_redact_split_secrets_and_tee_payloads() {
    let _guard = session_guard();
    let token = "api-secret-token";
    let host_secret = "bridge-key-999";
    let events = vec![
        json!({"choices": [{"index": 0, "delta": {"reasoning_content": "thinking bridge-"}}]}),
        json!({"choices": [{"index": 0, "delta": {"reasoning_content": "key-999 plan a"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "alpha api-se"}}]}),
        json!({"choices": [{"index": 0, "delta": {"content": "cret-token omega"}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
        usage_event(12, 3),
    ];
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(events)]);
    let config = config_for(&base, token);
    let tee = TeeCollector::new();
    let observer = tee.clone();
    let request = request_for(&config)
        .with_one_shot_prompt("hello")
        .with_redaction_secret(host_secret)
        .with_observer_tee(tee);
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        request,
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 0, "{err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains(&format!("thinking {REDACTED} plan a")), "{out}");
    assert!(out.contains(&format!("alpha {REDACTED} omega")), "{out}");
    assert!(
        out.find(&format!("thinking {REDACTED} plan a")).expect("reasoning")
            < out.find(&format!("alpha {REDACTED} omega")).expect("text")
    );
    assert!(!out.contains(token), "{out}");
    assert!(!out.contains(host_secret), "{out}");

    let event_types: Vec<i32> = observer.events().into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(
        event_types,
        vec![
            EVENT_CONTEXT_PRUNED,
            EVENT_REASONING,
            EVENT_REASONING,
            EVENT_REASONING,
            EVENT_TEXT,
            EVENT_TEXT,
            EVENT_TEXT,
            EVENT_TURN_FINISHED,
        ]
    );
    let reasoning: String = observer
        .of_type(EVENT_REASONING)
        .iter()
        .map(|payload| payload["delta"].as_str().expect("reasoning delta"))
        .collect();
    let text: String = observer
        .of_type(EVENT_TEXT)
        .iter()
        .map(|payload| payload["delta"].as_str().expect("text delta"))
        .collect();
    assert_eq!(reasoning, format!("thinking {REDACTED} plan a"));
    assert_eq!(text, format!("alpha {REDACTED} omega"));
    let pruned = observer.of_type(EVENT_CONTEXT_PRUNED);
    assert_eq!(pruned[0]["omitted_turns"], 0);
    assert_eq!(pruned[0]["omitted_tokens"], 0);
    let turn = &observer.of_type(EVENT_TURN_FINISHED)[0];
    assert_eq!(turn["finish_reason"], "stop");
    assert_eq!(turn["usage"]["total_tokens"], 15);
    assert!(turn.get("http_status").is_some());
    for (_, payload) in observer.events() {
        let serialized = payload.to_string();
        assert!(!serialized.contains(token), "{serialized}");
        assert!(!serialized.contains(host_secret), "{serialized}");
    }
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn tool_arguments_name_results_and_observer_payloads_are_redacted() {
    let _guard = session_guard();
    let token = "api-secret-token";
    let host_secret = "bridge-key-999";
    let tool_name_secret = "mock_echo";
    let arguments = json!({"text": format!("{host_secret} {token}")}).to_string();
    let mut first_events = tool_call_events(&[("call_secret", tool_name_secret, &arguments)]);
    first_events.push(usage_event(10, 5));
    let mut second_events = text_events("tool finished", "stop");
    second_events.push(usage_event(20, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_for(&base, token);
    let tee = TeeCollector::new();
    let observer = tee.clone();
    let request = request_for(&config)
        .with_redaction_secrets([host_secret, tool_name_secret])
        .with_observer_tee(tee);
    let mut input = MemoryInput::new("use tool\n/exit\n");
    let (code, out, err) = run_request(
        request,
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 0, "{err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains(REDACTED), "{out}");
    assert!(!out.contains(token), "{out}");
    assert!(!out.contains(host_secret), "{out}");
    assert!(!out.contains(tool_name_secret), "{out}");
    assert!(
        out.contains(&format!(
            "{{\"text\":\"{REDACTED} {REDACTED}\"}}"
        )),
        "{out}"
    );
    assert!(out.contains(&format!("[stats] tool step=2 {REDACTED}")), "{out}");
    assert!(out.contains(&format!("tools {REDACTED} x1")), "{out}");

    let started = &observer.of_type(EVENT_TOOL_CALL_STARTED)[0];
    assert_eq!(started["index"], 0);
    assert_eq!(started["id"], "call_secret");
    assert_eq!(started["name"], REDACTED);
    assert_eq!(
        started["arguments"],
        format!("{{\"text\":\"{REDACTED} {REDACTED}\"}}")
    );
    let finished = &observer.of_type(EVENT_TOOL_CALL_FINISHED)[0];
    assert_eq!(finished["id"], "call_secret");
    assert_eq!(finished["name"], REDACTED);
    assert_eq!(
        finished["content"],
        format!("{{\"echo\":\"{REDACTED} {REDACTED}\"}}")
    );
    assert_eq!(finished["is_error"], false);
    let turns = observer.of_type(EVENT_TURN_FINISHED);
    assert_eq!(turns[0]["finish_reason"], "tool_calls");
    assert_eq!(turns[1]["finish_reason"], "stop");
    assert!(turns[0].get("usage").is_some());
    for (_, payload) in observer.events() {
        let serialized = payload.to_string();
        assert!(!serialized.contains(token), "{serialized}");
        assert!(!serialized.contains(host_secret), "{serialized}");
        assert!(!serialized.contains(tool_name_secret), "{serialized}");
    }
    assert_eq!(captured.lock().expect("captured lock").len(), 2);
}

#[test]
fn host_secret_is_redacted_from_error_stats_and_notice_output() {
    let _guard = session_guard();
    let token = "api-secret-token";
    let host_secret = "bridge-key-999";
    let (base, _captured) = spawn_server(vec![ResponseSpec::status(
        "500 Internal Server Error",
        format!("{{\"error\":\"{host_secret} {token}\"}}"),
    )]);
    let config = config_for(&base, token);
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        one_shot_request(&config, "fail").with_redaction_secret(host_secret),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 1);
    assert!(err.contains("HTTP 500"), "{err}");
    assert!(err.contains(REDACTED), "{err}");
    assert!(!err.contains(token), "{err}");
    assert!(!err.contains(host_secret), "{err}");
    assert!(out.is_empty());

    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).triggering(shutdown.clone());
    let (notice_base, _notice_captured) = spawn_server(vec![reply]);
    let mut input = MemoryInput::new("ignored\n");
    let request = request_with_label(&config_for(&notice_base, token), "secret-label")
        .with_redaction_secret("secret-label")
        .with_redaction_secret(host_secret);
    let (code, out, err) = run_request(
        request,
        &mut input,
        SessionOptions::new(shutdown),
    );
    assert_eq!(code, 0);
    assert_eq!(
        err,
        format!("{REDACTED}: shutting down gracefully (press Ctrl+C again to force exit)\n")
    );
    assert!(out.contains("[stats] summary"));
    assert!(!out.contains("secret-label"));
    assert!(!out.contains(host_secret));

    let mut input = MemoryInput::new("hi\n");
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some(host_secret.to_owned());
    options.color_probe = ColorProbe::Fixed(None);
    let (code, out, err) = run_request(
        request_for(&config_for("http://127.0.0.1:1", token))
            .with_redaction_secret(host_secret),
        &mut input,
        options,
    );
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(err.contains("terminal does not support 256 colors"), "{err}");
    assert!(err.contains(REDACTED), "{err}");
    assert!(!err.contains(host_secret), "{err}");
}

#[test]
fn one_shot_write_error_reports_output_error_and_exits_nonzero() {
    let _guard = session_guard();
    let (base, _captured) = spawn_server(vec![ResponseSpec::sse(text_events("lost", "stop"))]);
    let config = config_for(&base, "");
    let mut input = MemoryInput::new("");
    let mut err = Vec::new();

    let code = run_session(
        one_shot_request(&config, "hello"),
        &mut input,
        FailingWriter,
        &mut err,
        SessionOptions::new(Shutdown::new()),
    );

    assert_eq!(code, 1);
    assert_eq!(
        String::from_utf8(err).expect("utf8 stderr"),
        "harness-cli: write output: disk full\n"
    );
}

struct ProviderState {
    pending: VecDeque<SyntheticEvent>,
    returned: HashSet<String>,
    acked: Vec<String>,
    next_calls: usize,
    empty_polls: usize,
    next_error: Option<String>,
    ack_error: Option<String>,
    wake_enabled: bool,
    wake_error: Option<String>,
    wake_bound: Option<libc::c_int>,
}

#[derive(Clone)]
struct TestProvider {
    state: Arc<Mutex<ProviderState>>,
}

impl TestProvider {
    fn new(events: Vec<SyntheticEvent>) -> Self {
        Self {
            state: Arc::new(Mutex::new(ProviderState {
                pending: events.into(),
                returned: HashSet::new(),
                acked: Vec::new(),
                next_calls: 0,
                empty_polls: 0,
                next_error: None,
                ack_error: None,
                wake_enabled: false,
                wake_error: None,
                wake_bound: None,
            })),
        }
    }

    fn with_wake(self) -> Self {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .wake_enabled = true;
        self
    }

    fn with_wake_error(self, message: &str) -> Self {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .wake_error = Some(message.to_owned());
        self
    }

    fn wake_bound(&self) -> Option<libc::c_int> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .wake_bound
    }

    fn with_empty_polls(self, count: usize) -> Self {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .empty_polls = count;
        self
    }

    fn with_next_error(self, message: &str) -> Self {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .next_error = Some(message.to_owned());
        self
    }

    fn with_ack_error(self, message: &str) -> Self {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ack_error = Some(message.to_owned());
        self
    }

    fn next_calls(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .next_calls
    }

    fn acked(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .acked
            .clone()
    }

    fn pending_ids(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pending
            .iter()
            .map(|event| event.id().to_owned())
            .collect()
    }
}

impl ExternalMessageProvider for TestProvider {
    fn bind_wake(&mut self, wake_fd: libc::c_int) -> Result<bool, String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(message) = state.wake_error.take() {
            return Err(message);
        }
        if !state.wake_enabled {
            return Ok(false);
        }
        state.wake_bound = Some(wake_fd);
        Ok(true)
    }

    fn next_message(&mut self) -> Result<Option<SyntheticEvent>, String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.next_calls += 1;
        if state.empty_polls > 0 {
            state.empty_polls -= 1;
            return Ok(None);
        }
        if let Some(message) = state.next_error.take() {
            return Err(message);
        }
        let Some(event) = state
            .pending
            .iter()
            .find(|event| !state.returned.contains(event.id()))
            .cloned()
        else {
            return Ok(None);
        };
        state.returned.insert(event.id().to_owned());
        Ok(Some(event))
    }

    fn acknowledge(&mut self, message_id: &str) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(message) = state.ack_error.take() {
            return Err(message);
        }
        state.acked.push(message_id.to_owned());
        state.returned.remove(message_id);
        if let Some(position) = state
            .pending
            .iter()
            .position(|event| event.id() == message_id)
        {
            state.pending.remove(position);
        }
        Ok(())
    }
}

fn external_event(id: &str, text: &str) -> SyntheticEvent {
    SyntheticEvent::new(
        id,
        "scheduler",
        "job_fired",
        text,
        json!({"job_id": "job-1", "outcome": "fired"}),
    )
    .expect("external event")
}

struct IdlePromptingInput {
    line: Option<String>,
    wake_fd: Option<libc::c_int>,
}

impl IdlePromptingInput {
    fn new(line: &str) -> Self {
        Self {
            line: Some(line.to_owned()),
            wake_fd: None,
        }
    }

    fn wake_fd(&self) -> Option<libc::c_int> {
        self.wake_fd
    }
}

impl LineInput for IdlePromptingInput {
    fn read_line(
        &mut self,
        _shutdown: &framework_core::CancellationToken,
        _secret: bool,
    ) -> ReadOutcome {
        match self.line.take() {
            Some(line) => ReadOutcome::Line(line),
            None => ReadOutcome::Eof,
        }
    }

    fn read_line_with_idle(
        &mut self,
        shutdown: &framework_core::CancellationToken,
        secret: bool,
        poll: &mut dyn FnMut() -> IdlePollResult,
        wake_fd: Option<libc::c_int>,
    ) -> ReadOutcome {
        self.wake_fd = wake_fd;
        match poll() {
            IdlePollResult::Continue => self.read_line(shutdown, secret),
            IdlePollResult::ExternalMessage(event) => ReadOutcome::ExternalMessage(event),
            IdlePollResult::Error(message) => ReadOutcome::Error(message),
        }
    }

    fn renders_prompt(&self) -> bool {
        true
    }
}

#[test]
fn external_notifications_deliver_as_one_batch_oldest_first_and_ack_on_success() {
    let _guard = session_guard();
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("batch handled", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![
        external_event("evt-1", "first job completed"),
        external_event("evt-2", "second job completed"),
    ]);
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("batch handled"), "{out}");
    assert!(out.contains("[notification] first job completed"), "{out}");
    assert!(out.contains("[notification] second job completed"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-1", "evt-2"]);
    assert!(provider.pending_ids().is_empty());
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 2);
    for (index, id) in ["evt-1", "evt-2"].iter().enumerate() {
        let content = messages[index]["content"].as_str().expect("content");
        assert!(content.contains(&format!("id=\"{id}\"")), "{content}");
    }
    let first = messages[0]["content"].as_str().expect("first content");
    let second = messages[1]["content"].as_str().expect("second content");
    assert!(first.contains("first job completed"), "{first}");
    assert!(second.contains("second job completed"), "{second}");
}

#[test]
fn external_notifications_share_the_first_step_of_a_pending_user_turn() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events(
        "user with notifications handled",
        "stop",
    ))]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-1", "queued notification")]);
    let mut input = MemoryInput::new("user prompt\n");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("user with notifications handled"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-1"]);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"], "user prompt");
    let notification = messages[1]["content"].as_str().expect("notification");
    assert!(notification.contains("id=\"evt-1\""), "{notification}");
}

#[test]
fn external_notification_arriving_mid_turn_renders_before_next_step() {
    let _guard = session_guard();
    let mut first_events = tool_call_events(&[(
        "call_echo",
        "mock_echo",
        "{\"text\":\"mid turn\"}",
    )]);
    first_events.push(usage_event(4, 2));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(text_events("after notification", "stop")),
    ]);
    let config = config_for(&base, "secret-token");
    let provider =
        TestProvider::new(vec![external_event("evt-mid", "arrived mid turn")]).with_empty_polls(1);
    let mut input = MemoryInput::new("run tool\n");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("after notification"), "{out}");
    assert!(out.contains("[notification] arrived mid turn"), "{out}");
    let tool_output = out.find("[mock_echo]").expect("tool output");
    let notification_output = out
        .find("[notification] arrived mid turn")
        .expect("notification output");
    assert!(tool_output < notification_output, "{out}");
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(second_messages.len(), 4);
    let notification = second_messages[3]["content"]
        .as_str()
        .expect("notification content");
    assert!(notification.contains("id=\"evt-mid\""), "{notification}");
    assert_eq!(provider.acked(), vec!["evt-mid"]);
}

#[test]
fn external_message_renders_synthetic_label_and_metadata() {
    let _guard = session_guard();
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("acknowledged", "stop"))]);
    let config = config_for(&base, "secret-token");
    let event = SyntheticEvent::new(
        "evt-7",
        "scheduler",
        "job_fired",
        "set living room lights",
        json!({"job_id": "job-42", "nested": {"reason": "complete"}}),
    )
    .expect("event");
    let provider = TestProvider::new(vec![event]);
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("acknowledged"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-7"]);
    let requests = captured.lock().expect("captured lock");
    let body = requests[0].json();
    let messages = body["messages"].as_array().expect("messages");
    let message = messages.last().expect("message");
    assert_eq!(message["role"], "user");
    let content = message["content"].as_str().expect("content");
    assert!(content.starts_with("[synthetic_event "), "{content}");
    assert!(content.contains("origin=\"external\""), "{content}");
    assert!(content.contains("source=\"scheduler\""), "{content}");
    assert!(content.contains("kind=\"job_fired\""), "{content}");
    assert!(content.contains("id=\"evt-7\""), "{content}");
    assert!(content.contains("\"job_id\":\"job-42\""), "{content}");
    assert!(content.contains("\"reason\":\"complete\""), "{content}");
    assert!(content.contains("\nset living room lights\n[/synthetic_event]"), "{content}");
}

#[test]
fn external_message_secrets_are_redacted_before_exposure() {
    let _guard = session_guard();
    let host_secret = "host-secret-value";
    let token = "api-secret-token";
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("done", "stop"))]);
    let config = config_for(&base, token);
    let event = SyntheticEvent::new(
        "evt-host-secret-value",
        "source-host-secret-value",
        "kind-host-secret-value",
        "payload host-secret-value and api-secret-token",
        json!({"token": "host-secret-value", "nested": ["api-secret-token"]}),
    )
    .expect("event");
    let provider = TestProvider::new(vec![event]);
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        request_for(&config)
            .with_external_messages(provider.clone())
            .with_redaction_secret(host_secret),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains(host_secret), "{out}");
    assert!(!out.contains(token), "{out}");
    assert_eq!(provider.acked(), vec!["evt-host-secret-value"]);
    let requests = captured.lock().expect("captured lock");
    let body = requests[0].json().to_string();
    assert!(!body.contains(host_secret), "{body}");
    assert!(!body.contains(token), "{body}");
    assert!(body.contains(REDACTED), "{body}");
    assert!(body.contains("synthetic_event"), "{body}");
}

#[test]
fn external_notification_failed_turn_retains_history_and_acks_after_user_turn_succeeds() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![
        ResponseSpec::status("500 Internal Server Error", "first failure"),
        ResponseSpec::sse(text_events("user turn recovered", "stop")),
    ]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-1", "retry me")]);
    let mut input = IdlePromptingInput::new("recover");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.contains("HTTP 500"), "{err}");
    assert!(out.contains("user turn recovered"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-1"]);
    assert!(provider.pending_ids().is_empty());
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let first = requests[0].json()["messages"].to_string();
    assert!(first.contains("evt-1"), "{first}");
    let second = requests[1].json()["messages"].to_string();
    assert_eq!(second.matches("evt-1").count(), 1, "{second}");
    assert!(second.contains("recover"), "{second}");
}

#[test]
fn external_message_ack_failure_exits_nonzero_without_retrying_turn() {
    let _guard = session_guard();
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("handled", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-9", "ack fails")])
        .with_ack_error("ack host-secret-value");
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        request_for(&config)
            .with_external_messages(provider.clone())
            .with_redaction_secret("host-secret-value"),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 1);
    assert!(err.contains("acknowledge external message"), "{err}");
    assert!(err.contains(REDACTED), "{err}");
    assert!(!err.contains("host-secret-value"), "{err}");
    assert!(out.contains("handled"), "{out}");
    assert!(provider.acked().is_empty());
    assert_eq!(provider.pending_ids(), vec!["evt-9"]);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn external_message_provider_error_redacts_secret_and_exits_nonzero() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-1", "unused")])
        .with_next_error("provider host-secret-value api-secret-token");
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        request_for(&config)
            .with_external_messages(provider.clone())
            .with_redaction_secret("host-secret-value"),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 1);
    assert!(err.contains("external message"), "{err}");
    assert!(err.contains(REDACTED), "{err}");
    assert!(!err.contains("host-secret-value"), "{err}");
    assert!(!err.contains("secret-token"), "{err}");
    assert!(out.contains("[stats] summary"), "{out}");
    assert!(provider.acked().is_empty());
    assert!(captured.lock().expect("captured lock").is_empty());
}

#[test]
fn external_message_one_shot_does_not_drain_provider() {
    let _guard = session_guard();
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("one shot response", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider =
        TestProvider::new(vec![external_event("evt-1", "do not drain")]).with_wake();
    let mut input = MemoryInput::new("");
    let (code, out, err) = run_request(
        one_shot_request(&config, "hello one shot")
            .with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("one shot response"), "{out}");
    assert_eq!(provider.next_calls(), 0);
    assert!(provider.wake_bound().is_none());
    assert!(provider.acked().is_empty());
    assert_eq!(provider.pending_ids(), vec!["evt-1"]);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let body = requests[0].json()["messages"].to_string();
    assert!(!body.contains("evt-1"), "{body}");
    assert!(body.contains("hello one shot"), "{body}");
}

#[test]
fn external_message_shutdown_skips_polling() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-1", "skipped")]);
    let shutdown = Shutdown::new();
    shutdown.trigger();
    let mut input = MemoryInput::new("ignored\n");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(shutdown),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert_eq!(provider.next_calls(), 0);
    assert!(provider.acked().is_empty());
    assert!(captured.lock().expect("captured lock").is_empty());
    assert!(out.contains("[stats] summary"), "{out}");
}

#[test]
fn external_message_delivers_through_injected_idle_input_poll() {
    let _guard = session_guard();
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("idle handled", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-3", "idle event")]);
    let mut input = IdlePromptingInput::new("/exit");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("idle handled"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-3"]);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let body = requests[0].json()["messages"].to_string();
    assert!(body.contains("evt-3"), "{body}");
    assert!(!body.contains("/exit"), "{body}");
}

#[test]
fn external_messages_deliver_as_batch_through_editor_idle_poll() {
    let _guard = session_guard();
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("editor idle handled", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![
        external_event("evt-4", "editor idle first"),
        external_event("evt-5", "editor idle second"),
    ]);
    let request = request_for(&config).with_external_messages(provider.clone());
    let steps = vec![
        InputStep::Timeout,
        InputStep::Bytes(b"/exit\r".to_vec()),
        InputStep::Eof,
    ];
    let (code, out, err, state) = run_editor_session_request(
        config,
        request,
        steps,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("editor idle handled"), "{out}");
    assert!(out.contains("[notification] editor idle first"), "{out}");
    assert!(out.contains("[notification] editor idle second"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-4", "evt-5"]);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let body = requests[0].json()["messages"].to_string();
    assert!(body.contains("evt-4"), "{body}");
    assert!(body.contains("evt-5"), "{body}");
    let state = state.borrow();
    assert_eq!(state.entered, 2);
    assert_eq!(state.left, 2);
}

#[test]
fn external_message_wake_descriptor_is_bound_and_passed_to_idle_input() {
    let _guard = session_guard();
    let (base, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("wake handled", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider =
        TestProvider::new(vec![external_event("evt-wake", "wake event")]).with_wake();
    let mut input = IdlePromptingInput::new("/exit");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("wake handled"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-wake"]);
    assert!(provider.wake_bound().is_some_and(|fd| fd >= 0));
    assert!(input.wake_fd().is_some_and(|fd| fd >= 0));
}

#[test]
fn external_message_idle_input_keeps_polling_without_wake_binding() {
    let _guard = session_guard();
    let (base, _captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("poll handled", "stop"))]);
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(vec![external_event("evt-poll", "poll event")]);
    let mut input = IdlePromptingInput::new("/exit");
    let (code, out, err) = run_request(
        request_for(&config).with_external_messages(provider.clone()),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("poll handled"), "{out}");
    assert_eq!(provider.acked(), vec!["evt-poll"]);
    assert!(provider.wake_bound().is_none());
    assert!(input.wake_fd().is_none());
}

#[test]
fn external_message_wake_binding_failure_redacts_and_exits_nonzero() {
    let _guard = session_guard();
    let (base, _captured) = spawn_server(Vec::new());
    let config = config_for(&base, "secret-token");
    let provider = TestProvider::new(Vec::new()).with_wake_error("host secret-token broke");
    let mut input = MemoryInput::new("line\n");
    let (code, _out, err) = run_request(
        request_for(&config).with_external_messages(provider),
        &mut input,
        SessionOptions::new(Shutdown::new()),
    );
    assert_eq!(code, 1);
    assert!(
        err.contains(&format!("external message wake: host {REDACTED} broke")),
        "{err}"
    );
    assert!(!err.contains("secret-token"), "{err}");
}

struct ScriptProviderState {
    replies: VecDeque<Result<Option<SyntheticEvent>, String>>,
    acked: Vec<String>,
    ack_error: Option<String>,
}

#[derive(Clone)]
struct ScriptProvider {
    state: Arc<Mutex<ScriptProviderState>>,
}

impl ScriptProvider {
    fn new(replies: Vec<Result<Option<SyntheticEvent>, String>>) -> Self {
        Self {
            state: Arc::new(Mutex::new(ScriptProviderState {
                replies: replies.into(),
                acked: Vec::new(),
                ack_error: None,
            })),
        }
    }

    fn with_ack_error(self, message: &str) -> Self {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .ack_error = Some(message.to_owned());
        self
    }

    fn acked(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .acked
            .clone()
    }
}

impl ExternalMessageProvider for ScriptProvider {
    fn next_message(&mut self) -> Result<Option<SyntheticEvent>, String> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .replies
            .pop_front()
            .unwrap_or(Ok(None))
    }

    fn acknowledge(&mut self, message_id: &str) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(message) = state.ack_error.take() {
            return Err(message);
        }
        state.acked.push(message_id.to_owned());
        Ok(())
    }
}

#[test]
fn notification_source_promotes_all_pending_oldest_first_and_acks_original_ids() {
    let provider = ScriptProvider::new(vec![
        Ok(Some(external_event("evt-1", "first"))),
        Ok(Some(external_event("evt-2", "second"))),
        Ok(Some(external_event("evt-3", "third"))),
        Ok(None),
    ]);
    let handle = ExternalMessageHandle::new(provider.clone());
    let mut source =
        ExternalNotificationSource::new(handle, Redactor::for_session("secret-token", &[]));

    let batch = source.poll_notifications().expect("batch");
    let contents: Vec<String> = batch
        .iter()
        .map(|notification| {
            format!(
                "{}:{}",
                notification.ack_id(),
                notification.event().text()
            )
        })
        .collect();
    assert_eq!(
        contents,
        vec!["evt-1:first", "evt-2:second", "evt-3:third"]
    );
    assert!(provider.acked().is_empty());

    for notification in &batch {
        source
            .acknowledge_notification(notification.ack_id())
            .expect("ack");
    }
    assert_eq!(provider.acked(), vec!["evt-1", "evt-2", "evt-3"]);
}

#[test]
fn notification_source_redacts_events_and_errors_and_preserves_original_ack_id() {
    let host_secret = "host-secret-value";
    let token = "api-secret-token";
    let event = SyntheticEvent::new(
        "evt-host-secret-value",
        "source-host-secret-value",
        "kind-host-secret-value",
        "payload host-secret-value and api-secret-token",
        json!({"token": "host-secret-value", "nested": ["api-secret-token"]}),
    )
    .expect("event");
    let provider = ScriptProvider::new(vec![Ok(Some(event)), Ok(None)]);
    let handle = ExternalMessageHandle::new(provider.clone());
    let redactor = Redactor::for_session(token, &[host_secret.to_owned()]);
    let mut source = ExternalNotificationSource::new(handle, redactor);

    let batch = source.poll_notifications().expect("batch");
    assert_eq!(batch.len(), 1);
    let notification = &batch[0];
    let event = notification.event();
    assert_eq!(notification.ack_id(), "evt-host-secret-value");
    let exposed = format!(
        "{} {} {} {} {}",
        event.id(),
        event.source(),
        event.kind(),
        event.text(),
        event.metadata_json()
    );
    assert!(!exposed.contains(host_secret), "{exposed}");
    assert!(!exposed.contains(token), "{exposed}");
    assert!(exposed.contains(REDACTED), "{exposed}");
    source
        .acknowledge_notification(notification.ack_id())
        .expect("ack");
    assert_eq!(provider.acked(), vec!["evt-host-secret-value"]);

    let provider = ScriptProvider::new(vec![Err(format!(
        "provider {host_secret} {token}"
    ))]);
    let handle = ExternalMessageHandle::new(provider);
    let redactor = Redactor::for_session(token, &[host_secret.to_owned()]);
    let mut source = ExternalNotificationSource::new(handle, redactor);
    let error = source
        .poll_notifications()
        .expect_err("provider error should surface");
    assert!(!error.contains(host_secret), "{error}");
    assert!(!error.contains(token), "{error}");
    assert!(error.contains(REDACTED), "{error}");
}

#[test]
fn notification_source_redacts_and_retries_acknowledgement_errors() {
    let host_secret = "host-secret-value";
    let token = "api-secret-token";
    let provider = ScriptProvider::new(vec![
        Ok(Some(external_event("evt-ack", "ack me"))),
        Ok(None),
    ])
    .with_ack_error("ack host-secret-value api-secret-token");
    let handle = ExternalMessageHandle::new(provider.clone());
    let redactor = Redactor::for_session(token, &[host_secret.to_owned()]);
    let mut source = ExternalNotificationSource::new(handle, redactor);
    let batch = source.poll_notifications().expect("batch");
    let ack_id = batch[0].ack_id().to_owned();

    let error = source
        .acknowledge_notification(&ack_id)
        .expect_err("ack error should surface");
    assert!(!error.contains(host_secret), "{error}");
    assert!(!error.contains(token), "{error}");
    assert!(error.contains(REDACTED), "{error}");
    assert!(provider.acked().is_empty());

    source
        .acknowledge_notification(&ack_id)
        .expect("ack retry");
    assert_eq!(provider.acked(), vec!["evt-ack"]);
}

#[test]
fn notification_source_buffers_partial_batch_before_provider_error() {
    let provider = ScriptProvider::new(vec![
        Ok(Some(external_event("evt-1", "buffered"))),
        Err("provider failed".to_owned()),
    ]);
    let handle = ExternalMessageHandle::new(provider);
    let mut source =
        ExternalNotificationSource::new(handle, Redactor::for_session("secret-token", &[]));

    let error = source
        .poll_notifications()
        .expect_err("provider error should surface");
    assert_eq!(error, "provider failed");
    let batch = source.poll_notifications().expect("buffered batch");
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].ack_id(), "evt-1");
    assert_eq!(batch[0].event().text(), "buffered");
}
