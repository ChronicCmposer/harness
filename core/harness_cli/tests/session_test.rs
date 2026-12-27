use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use framework::{
    CancellationToken, ChatMessage, PromptInput, PromptTokenCounter, ToolDefinition,
    exact_prompt_counter_for_model,
};
use framework_session::theme::{StyleRole, Theme};
use harness_cli::config::Config;
use harness_cli::editor::{Editor, Terminal};
use harness_cli::input::MemoryInput;
use harness_cli::session::{Session, SessionOptions, run_session};
use harness_cli::signal::{
    FORCE, GRACEFUL, RUNNING, Shutdown, ShutdownMonitor, ShutdownState, global_signal_state,
    install_signal_handlers,
};
use harness_cli::{COMMIT, VERSION};
use serde_json::{Value, json};

static SESSION_LOCK: Mutex<()> = Mutex::new(());
static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
const SHUTDOWN_NOTICE: &str =
    "harness-cli: shutting down gracefully (press Ctrl+C again to force exit)";
const INTERRUPT_NOTICE: &str = "harness-cli: input cancelled (press Ctrl+C again to exit)";

fn session_guard() -> MutexGuard<'static, ()> {
    SESSION_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
            "harness-cli-session-{label}-{}-{nanos}-{id}",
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
    let arguments = json!({"version": "3.15.2", "code": "2 ** 5"}).to_string();
    let mut events = tool_call_events(&[
        ("call_py", "python_eval", &arguments),
        ("call_info", "build_info", "{}"),
    ]);
    events.push(usage_event(10, 5));
    ResponseSpec::sse(events)
}

fn text_reply(content: &str, prompt_tokens: u64, completion_tokens: u64) -> ResponseSpec {
    let mut events = text_events(content, "stop");
    events.push(usage_event(prompt_tokens, completion_tokens));
    ResponseSpec::sse(events)
}

fn config_for(base_url: &str, token: &str) -> Config {
    Config::with_required(token.to_owned(), format!("{base_url}/v1"))
        .validate()
        .expect("valid config")
}

fn config_with_available(base_url: &str, available: usize) -> Config {
    let mut config = Config::with_required(String::new(), format!("{base_url}/v1"));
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

fn run_harness(config: Config, input_text: &str, shutdown: Shutdown) -> (u8, String, String) {
    let mut input = MemoryInput::new(input_text);
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = Vec::new();
    let options = SessionOptions::new(shutdown);
    let code = run_session(config, &mut input, writer, &mut err, options);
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

fn tool_definitions() -> Vec<ToolDefinition> {
    let config = config_for("http://127.0.0.1:1", "");
    let theme = Theme::from_settings(&config.color_settings(), false).expect("theme");
    let session: Session<Vec<u8>> = Session::new(&config, Vec::new(), theme).expect("session");
    session.agent().tool_definitions().to_vec()
}

fn count_prompt_tokens(
    counter: &dyn PromptTokenCounter,
    messages: Vec<ChatMessage>,
    tools: &[ToolDefinition],
) -> usize {
    let input = PromptInput::new(messages).with_tools(tools.to_vec());
    counter.count_prompt_tokens(&input).expect("prompt tokens")
}

fn wait_until(condition: impl Fn() -> bool) -> bool {
    for _ in 0..400 {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    condition()
}

enum InputStep {
    Bytes(Vec<u8>),
    Eof,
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
        Ok(!self.state.borrow().input.is_empty())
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
        }
    }
}

fn run_editor_session(
    config: Config,
    bytes_per_turn: Vec<Vec<u8>>,
    options: SessionOptions,
) -> (u8, String, String, Rc<RefCell<FakeState>>) {
    let theme = Theme::from_settings(&config.color_settings(), options.stdout_is_tty)
        .expect("theme");
    let mut steps: Vec<InputStep> = bytes_per_turn.into_iter().map(InputStep::Bytes).collect();
    steps.push(InputStep::Eof);
    let (terminal, terminal_state) = FakeTerminal::new(steps, 40);
    let err_buffer = Arc::new(Mutex::new(Vec::new()));
    let editor_errors = SharedWriter {
        buffer: Arc::clone(&err_buffer),
    };
    let mut editor =
        Editor::with_error_writer(terminal, theme, Box::new(editor_errors));
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = SharedWriter {
        buffer: Arc::clone(&err_buffer),
    };
    let code = run_session(config, &mut editor, writer, &mut err, options);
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
    assert_eq!(names, vec!["build_info", "python_eval"]);
    let build_info = body["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .find(|tool| tool["function"]["name"] == "build_info")
        .expect("build_info definition");
    assert_eq!(
        build_info["function"]["parameters"],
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
fn python_eval_tool_roundtrip_executes_real_tool() {
    let _guard = session_guard();
    let arguments = json!({"version": "3.15.2", "code": "6 * 7"}).to_string();
    let mut first_events = tool_call_events(&[("call_py", "python_eval", &arguments)]);
    first_events.push(usage_event(10, 5));
    let mut second_events = text_events("the answer is 42", "stop");
    second_events.push(usage_event(20, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "compute\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[python_eval]"));
    assert!(out.contains("\"ok\":true"));
    assert!(out.contains("\"result\":\"42\""));
    assert!(out.contains("the answer is 42"));
    assert!(out.contains("[stats] tool step=2 python_eval"));
    assert!(out.contains(" ok"));
    assert!(out.contains("tools python_eval x1"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second = requests[1].json();
    let messages = second["messages"].as_array().expect("messages");
    let roles: Vec<&str> = messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool"]);
    assert_eq!(messages[1]["tool_calls"][0]["id"], "call_py");
    assert_eq!(messages[2]["tool_call_id"], "call_py");
    let tool_content = messages[2]["content"].as_str().expect("tool content");
    let envelope: Value = serde_json::from_str(tool_content).expect("python_eval envelope");
    assert_eq!(envelope["ok"], true);
    assert_eq!(envelope["result"], "42");
}

#[test]
fn build_info_tool_roundtrip_returns_version_and_commit() {
    let _guard = session_guard();
    let mut first_events = tool_call_events(&[("call_info", "build_info", "{}")]);
    first_events.push(usage_event(8, 2));
    let mut second_events = text_events("build info ok", "stop");
    second_events.push(usage_event(16, 3));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_for(&base, "");

    let (code, out, err) = run_harness(config, "info\n", Shutdown::new());

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[build_info]"));
    assert!(out.contains("build info ok"));
    assert!(out.contains("tools build_info x1"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second = requests[1].json();
    let tool_content = second["messages"][2]["content"]
        .as_str()
        .expect("tool content");
    let parsed: Value = serde_json::from_str(tool_content).expect("build_info JSON");
    assert_eq!(
        parsed,
        json!({"version": VERSION, "commit": COMMIT})
    );
    assert!(parsed.get("configPath").is_none());
}

#[test]
fn multiple_tool_rounds_handle_sequential_tools() {
    let _guard = session_guard();
    let arguments = json!({"version": "3.15.2", "code": "2 + 2"}).to_string();
    let mut first_events = tool_call_events(&[("call_info", "build_info", "{}")]);
    first_events.push(usage_event(7, 2));
    let mut second_events = tool_call_events(&[("call_py", "python_eval", &arguments)]);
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
    assert!(out.contains("[build_info]"));
    assert!(out.contains("[python_eval]"));
    assert!(out.contains("all done"));
    assert!(out.contains("assistant_steps=3 tool_calls=2"));
    assert!(out.contains("build_info x1"));
    assert!(out.contains("python_eval x1"));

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
fn tool_argument_and_python_errors_render_and_continue_turn() {
    let _guard = session_guard();
    let raising = json!({"version": "3.15.2", "code": "raise ValueError('boom')"}).to_string();
    let malformed = tool_call_events(&[("call_bad", "python_eval", "{not-json")]);
    let failing = tool_call_events(&[("call_raise", "python_eval", &raising)]);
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
    assert!(out.contains("\"ok\":false"));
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
    let tools = tool_definitions();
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
    let tools = tool_definitions();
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
fn shutdown_state_is_two_stage() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    assert_eq!(shutdown.raw_state(), RUNNING);
    assert_eq!(shutdown.state(), ShutdownState::Running);
    assert!(!shutdown.is_shutting_down());

    assert_eq!(shutdown.trigger(), ShutdownState::ShuttingDown);
    assert_eq!(shutdown.raw_state(), GRACEFUL);
    assert!(shutdown.is_shutting_down());
    assert!(!shutdown.request_graceful());

    assert_eq!(shutdown.trigger(), ShutdownState::ForceExit);
    assert_eq!(shutdown.raw_state(), FORCE);
    assert!(shutdown.force_exit_requested());
    assert_eq!(shutdown.trigger(), ShutdownState::ForceExit);

    let other = Shutdown::new();
    assert!(other.request_graceful());
    assert_eq!(other.state(), ShutdownState::ShuttingDown);
    other.request_force();
    assert_eq!(other.raw_state(), FORCE);
}

#[test]
fn shutdown_monitor_cancels_token_and_joins() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let token = CancellationToken::new();
    let mut monitor = ShutdownMonitor::start(shutdown.clone(), token.clone(), false);
    assert!(!token.is_cancelled());
    assert_eq!(shutdown.trigger(), ShutdownState::ShuttingDown);
    assert!(wait_until(|| token.is_cancelled()));
    monitor.stop();
    assert!(token.is_cancelled());

    let forced = Shutdown::new();
    let forced_token = CancellationToken::new();
    let mut forced_monitor =
        ShutdownMonitor::start(forced.clone(), forced_token.clone(), false);
    assert_eq!(forced.trigger(), ShutdownState::ShuttingDown);
    assert_eq!(forced.trigger(), ShutdownState::ForceExit);
    assert!(wait_until(|| {
        forced_token.is_cancelled() && forced.force_exit_requested()
    }));
    forced_monitor.stop();
}

#[test]
fn signal_handlers_expose_two_stage_global_state() {
    let _guard = session_guard();
    install_signal_handlers().expect("install handlers");
    assert_eq!(global_signal_state(), RUNNING);
    assert_eq!(unsafe { libc::raise(libc::SIGINT) }, 0);
    assert_eq!(global_signal_state(), GRACEFUL);
    assert_eq!(unsafe { libc::raise(libc::SIGTERM) }, 0);
    assert_eq!(global_signal_state(), FORCE);
    install_signal_handlers().expect("reset handlers");
    assert_eq!(global_signal_state(), RUNNING);
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGTERM, libc::SIG_DFL);
    }
}

#[test]
fn config_file_themed_editor_streams_tools_visual_search_and_history() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![
        tool_reply(),
        text_reply("computed both tools", 20, 4),
        text_reply("second editor reply", 30, 5),
        text_reply("history editor reply", 40, 6),
    ]);
    let temp = TempDir::new("editor-e2e");
    let config_path = temp.path().join("config.json");
    let mut config = config_for(&base, "");
    config.agent_response_color = "#00ff00".to_owned();
    config.thinking_text_color = "#0000ff".to_owned();
    config.tool_call_color = "#ff00ff".to_owned();
    Config::write_atomic(&config_path, &config).expect("write config");
    let loaded = Config::load_from_path(&config_path).expect("load config");
    let theme = Theme::from_settings(&loaded.color_settings(), true).expect("theme");

    let bytes_per_turn = vec![
        b"line one\x1b[13;2uline two\r".to_vec(),
        b"alpha beta gamma\x1b[27u/beta\rved\r".to_vec(),
        b"\x1b[A\r".to_vec(),
    ];
    let mut options = SessionOptions::new(Shutdown::new());
    options.stdout_is_tty = true;
    options.term = Some("xterm-256color".to_owned());

    let (code, out, err, terminal_state) =
        run_editor_session(loaded, bytes_per_turn, options);

    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains(&theme.style(StyleRole::AgentResponse, "computed both tools")));
    assert!(out.contains(&theme.style(StyleRole::ToolCall, "[build_info]")));
    assert!(out.contains("\"result\":\"32\""));
    assert!(out.contains("computed both tools"));
    assert!(out.contains("second editor reply"));
    assert!(out.contains("history editor reply"));
    assert!(out.contains("turns=3 assistant_steps=4 tool_calls=2"));
    assert!(out.contains("python_eval x1"));
    assert!(out.contains("build_info x1"));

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
fn config_file_override_with_tight_budget_prunes_context() {
    let _guard = session_guard();
    let tools = tool_definitions();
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
    let temp = TempDir::new("prune-config");
    let config_path = temp.path().join("config.json");
    let mut config = config_for(&base, "");
    config.context_window_tokens =
        available + config.reserved_output_tokens + config.safety_margin_tokens;
    Config::write_atomic(&config_path, &config).expect("write config");
    let loaded = Config::load_from_path(&config_path).expect("load config");

    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut input = MemoryInput::new("first question\nsecond question\n");
    let mut err = Vec::new();
    let code = run_session(
        loaded,
        &mut input,
        writer,
        &mut err,
        SessionOptions::new(Shutdown::new()),
    );
    let out = String::from_utf8(
        buffer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone(),
    )
    .expect("utf8 stdout");
    let err = String::from_utf8(err).expect("utf8 stderr");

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
    let temp = TempDir::new("shutdown-e2e");
    let config_path = temp.path().join("config.json");
    let config = config_for("http://127.0.0.1:1", "");
    Config::write_atomic(&config_path, &config).expect("write config");
    let loaded = Config::load_from_path(&config_path).expect("load config");

    let (code, out, err, terminal_state) = run_editor_session(
        loaded.clone(),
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
        loaded,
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
