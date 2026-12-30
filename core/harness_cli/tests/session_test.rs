use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use framework::libharness_build_info;
use framework_session::input::MemoryInput;
use framework_session::session::SessionOptions;
use framework_session::signal::Shutdown;
use harness_cli::{COMMIT, VERSION, config::Config, host::run_host_session};
use python_eval_config::SUPPORTED_VERSION;
use serde_json::{Value, json};

static SESSION_LOCK: Mutex<()> = Mutex::new(());
static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn session_guard() -> std::sync::MutexGuard<'static, ()> {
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
            "harness-cli-host-{label}-{}-{nanos}-{id}",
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

    fn triggering(mut self, shutdown: Shutdown) -> Self {
        self.trigger = Some((shutdown, false));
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

fn config_for(base_url: &str, token: &str) -> Config {
    Config::with_required(token.to_owned(), format!("{base_url}/v1"))
        .validate()
        .expect("valid config")
}

fn run_host(
    config: Config,
    config_path: Option<PathBuf>,
    input_text: &str,
    shutdown: Shutdown,
) -> (u8, String, String) {
    let mut input = MemoryInput::new(input_text);
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer = SharedWriter {
        buffer: Arc::clone(&buffer),
    };
    let mut err = Vec::new();
    let code = run_host_session(
        config,
        config_path,
        &mut input,
        writer,
        &mut err,
        SessionOptions::new(shutdown),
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

#[test]
fn host_session_registers_python_eval_and_build_info_from_config() {
    let _guard = session_guard();
    let mut events = text_events("config integration reply", "stop");
    events.push(usage_event(12, 3));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(events)]);
    let mut config = config_for(&base, "secret-token");
    config.system_prompt = "You are the host harness.".to_owned();

    let (code, out, err) = run_host(config, None, "hi\n", Shutdown::new());

    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("config integration reply"));
    assert!(out.contains("[stats] summary"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    assert!(requests[0].head.starts_with("POST /v1/chat/completions HTTP/1.1"));
    assert!(requests[0].head.contains("Authorization: Bearer secret-token"));
    let body = requests[0].json();
    assert_eq!(body["model"], "minicpm5-2b");
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][0]["content"], "You are the host harness.");
    assert_eq!(body["messages"][1]["content"], "hi");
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
        build_info["function"]["description"],
        "Return build and configuration information for this harness."
    );
    assert_eq!(
        build_info["function"]["parameters"],
        json!({"type": "object", "properties": {}})
    );
}

#[test]
fn python_eval_tool_roundtrip_executes_real_python_tool() {
    let _guard = session_guard();
    let arguments = json!({"version": SUPPORTED_VERSION, "code": "6 * 7"}).to_string();
    let mut first_events = tool_call_events(&[("call_py", "python_eval", &arguments)]);
    first_events.push(usage_event(10, 5));
    let mut second_events = text_events("the answer is 42", "stop");
    second_events.push(usage_event(20, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
    ]);
    let config = config_for(&base, "");

    let (code, out, err) = run_host(config, None, "compute\n", Shutdown::new());

    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[python_eval]"));
    assert!(out.contains("\"ok\":true"));
    assert!(out.contains("\"result\":\"42\""));
    assert!(out.contains("the answer is 42"));
    assert!(out.contains("[stats] tool step=2 python_eval"));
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
    let tool_content = messages[2]["content"].as_str().expect("tool content");
    let envelope: Value = serde_json::from_str(tool_content).expect("python_eval envelope");
    assert_eq!(envelope["ok"], true);
    assert_eq!(envelope["result"], "42");
}

#[test]
fn build_info_tool_returns_version_commit_and_optional_config_path() {
    let _guard = session_guard();
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse({
            let mut events = tool_call_events(&[("call_info", "build_info", "{}")]);
            events.push(usage_event(8, 2));
            events
        }),
        ResponseSpec::sse(text_events("build info ok", "stop")),
    ]);
    let config = config_for(&base, "");
    let temp = TempDir::new("build-info");
    let config_path = temp.path().join("config.json");

    let (code, out, err) = run_host(
        config.clone(),
        Some(config_path.clone()),
        "info\n",
        Shutdown::new(),
    );

    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[build_info]"));
    assert!(out.contains("build info ok"));
    assert!(out.contains("tools build_info x1"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let parsed: Value = serde_json::from_str(
        requests[1].json()["messages"][2]["content"]
            .as_str()
            .expect("tool content"),
    )
    .expect("build_info JSON");
    assert_eq!(
        parsed,
        json!({
            "version": VERSION,
            "commit": COMMIT,
            "configPath": config_path.to_str().expect("utf8 config path"),
            "libharness": libharness_build_info(),
        })
    );
    drop(requests);

    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse({
            let mut events = tool_call_events(&[("call_info", "build_info", "{}")]);
            events.push(usage_event(8, 2));
            events
        }),
        ResponseSpec::sse(text_events("build info without config path", "stop")),
    ]);
    let config = config_for(&base, "");
    let (code, out, err) = run_host(config, None, "info\n", Shutdown::new());
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("build info without config path"));
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let parsed: Value = serde_json::from_str(
        requests[1].json()["messages"][2]["content"]
            .as_str()
            .expect("tool content"),
    )
    .expect("build_info JSON");
    assert_eq!(
        parsed,
        json!({
            "version": VERSION,
            "commit": COMMIT,
            "libharness": libharness_build_info(),
        })
    );
    assert!(parsed.get("configPath").is_none());
}

#[test]
fn host_session_uses_harness_cli_program_label_for_shutdown_notice() {
    let _guard = session_guard();
    let shutdown = Shutdown::new();
    let reply = ResponseSpec::sse(text_events("late", "stop")).triggering(shutdown.clone());
    let (base, captured) = spawn_server(vec![reply]);
    let config = config_for(&base, "");

    let (code, out, err) = run_host(config, None, "ignored\n", shutdown);

    assert_eq!(code, 0);
    assert_eq!(
        err,
        "harness-cli: shutting down gracefully (press Ctrl+C again to force exit)\n"
    );
    assert!(out.contains("[stats] summary"));
    assert!(!out.contains("late"));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn host_wrapper_reports_config_validation_error_before_runtime_start() {
    let _guard = session_guard();
    let mut config = config_for("http://127.0.0.1:1", "");
    config.text_color = "#12345".to_owned();

    let (code, out, err) = run_host(config, None, "hi\n", Shutdown::new());

    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert_eq!(err, "harness-cli: invalid config: textColor must be #RRGGBB\n");
}
