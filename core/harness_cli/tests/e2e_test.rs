use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use harness_cli_core::config::Config;
use harness_cli_core::{COMMIT, VERSION};
use python_eval_config::SUPPORTED_VERSION;
use serde_json::{Value, json};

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
            "harness-cli-e2e-{label}-{}-{nanos}-{id}",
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

fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case(name)
            .then(|| value.trim())
    })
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
    let arguments = json!({"version": SUPPORTED_VERSION, "code": "2 ** 5"}).to_string();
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

fn binary_path() -> PathBuf {
    let path = PathBuf::from(std::env::var("HARNESS_CLI_BIN").expect("HARNESS_CLI_BIN"));
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .expect("current dir")
            .join(path)
    }
}

fn run_binary_with(
    args: &[&str],
    stdin: &str,
    cwd: Option<&Path>,
    env: &[(&str, Option<&str>)],
) -> (i32, String, String) {
    let mut command = Command::new(binary_path());
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    for (key, value) in env {
        match value {
            Some(value) => {
                command.env(key, value);
            }
            None => {
                command.env_remove(key);
            }
        }
    }
    let mut child = command.spawn().expect("spawn harness_cli");
    {
        let mut handle = child.stdin.take().expect("stdin");
        handle.write_all(stdin.as_bytes()).expect("write child stdin");
    }
    let output = child.wait_with_output().expect("wait for harness_cli");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8(output.stdout).expect("utf8 child stdout"),
        String::from_utf8(output.stderr).expect("utf8 child stderr"),
    )
}

fn run_binary(args: &[&str], stdin: &str) -> (i32, String, String) {
    run_binary_with(args, stdin, None, &[])
}

fn write_config(base_url: &str, path: &Path) {
    let config = Config::with_required(String::new(), format!("{base_url}/v1"))
        .validate()
        .expect("valid config");
    Config::write_atomic(path, &config).expect("write config");
}

fn build_info_reply() -> ResponseSpec {
    let mut events = tool_call_events(&[("call_info", "build_info", "{}")]);
    events.push(usage_event(8, 2));
    ResponseSpec::sse(events)
}

fn build_info_output(config_path: Option<&str>) -> Value {
    let mut output = json!({
        "version": VERSION,
        "commit": COMMIT,
        "libharness": {
            "version": VERSION,
            "commit": COMMIT,
        },
    });
    if let Some(config_path) = config_path {
        output["configPath"] = json!(config_path);
    }
    output
}

fn parse_build_info(requests: &[CapturedRequest], request_index: usize) -> Value {
    let body = requests[request_index].json();
    let content = body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .find(|message| message["tool_call_id"] == "call_info")
        .and_then(|message| message["content"].as_str())
        .expect("build_info tool content");
    serde_json::from_str(content).expect("build_info JSON")
}

#[test]
fn binary_help_version_and_invalid_arguments() {
    let (code, out, err) = run_binary(&["--help"], "");
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("usage: harness-cli [--help | --version | --config <path>]"));
    assert!(out.contains("--help"));
    assert!(out.contains("--version"));
    assert!(out.contains("--config <path>"));

    let (code, out, err) = run_binary(&["--version"], "");
    assert_eq!(code, 0);
    assert!(err.is_empty(), "{err}");
    assert_eq!(out, format!("harness-cli {VERSION} ({COMMIT})\n"));

    let (code, out, err) = run_binary(&["--nope"], "");
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains("harness-cli: unknown argument: --nope"));
    assert!(err.contains("usage: harness-cli"));

    let (code, out, err) = run_binary(&["--config"], "");
    assert_eq!(code, 2);
    assert!(out.is_empty());
    assert!(err.contains("--config requires a path"));
}

#[test]
fn binary_bootstraps_config_at_path_override_and_runs_tool_repl() {
    let (base, captured) = spawn_server(vec![
        tool_reply(),
        text_reply("binary tool reply", 20, 4),
        text_reply("binary second reply", 30, 5),
    ]);
    let temp = TempDir::new("binary-bootstrap");
    let config_path = temp.path().join("nested").join("config.json");
    let stdin = format!("\n{base}/v1\nfirst turn\nsecond turn\n");

    let (code, out, err) = run_binary(
        &["--config", config_path.to_str().expect("config path")],
        &stdin,
    );

    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.contains("apiToken (optional): "), "{err}");
    assert!(err.contains("baseUrl: "), "{err}");
    assert!(!err.contains("harness-cli:"), "{err}");
    let saved = fs::read_to_string(&config_path).expect("saved config");
    let parsed = Config::parse_json(&saved).expect("saved config parses");
    assert_eq!(parsed.api_token, "");
    assert_eq!(parsed.base_url, format!("{base}/v1"));
    assert_eq!(parsed.model, "minicpm5-2b");
    let mode = fs::metadata(&config_path)
        .expect("config metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    assert!(out.contains("[python_eval]"));
    assert!(out.contains("\"result\":\"32\""));
    assert!(out.contains("[build_info]"));
    assert!(out.contains(&format!("\"version\":\"{VERSION}\"")));
    assert!(out.contains(&format!("\"commit\":\"{COMMIT}\"")));
    assert!(out.contains("\"configPath\":"));
    assert!(out.contains("\"libharness\":"));
    assert!(out.contains("binary tool reply"));
    assert!(out.contains("binary second reply"));
    assert!(out.contains("turns=2 assistant_steps=3 tool_calls=2"));
    assert!(out.contains("python_eval x1"));
    assert!(out.contains("build_info x1"));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    assert!(!requests[0].head.to_ascii_lowercase().contains("authorization"));
    let session_ids: Vec<&str> = requests
        .iter()
        .map(|request| header_value(&request.head, "x-opencode-session").expect("session header"))
        .collect();
    assert_eq!(session_ids.len(), 3);
    assert!(session_ids.iter().all(|id| *id == session_ids[0]));
    assert!(
        session_ids[0].starts_with("ses_")
            && session_ids[0].len() == 36
            && session_ids[0][4..].bytes().all(|byte| byte.is_ascii_hexdigit())
    );
    assert_eq!(requests[0].json()["messages"][0]["content"], "first turn");
    let tool_round = requests[1].json();
    let roles: Vec<&str> = tool_round["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool", "tool"]);
    assert_eq!(requests[2].json()["messages"][5]["content"], "second turn");
    let expected_config_path = fs::canonicalize(&config_path).expect("canonical config path");
    assert_eq!(
        parse_build_info(&requests, 1),
        build_info_output(Some(
            expected_config_path.to_str().expect("utf8 config path")
        ))
    );
}

#[test]
fn binary_build_info_reports_absolute_config_path_for_relative_override() {
    let (base, captured) = spawn_server(vec![
        build_info_reply(),
        text_reply("relative config path ok", 10, 3),
    ]);
    let temp = TempDir::new("relative-config-path");
    let nested = temp.path().join("nested");
    fs::create_dir_all(&nested).expect("create nested config dir");
    let config_path = nested.join("config.json");
    write_config(&base, &config_path);
    let relative_arg = Path::new("nested").join("config.json");
    let (code, out, err) = run_binary_with(
        &["--config", relative_arg.to_str().expect("relative config path")],
        "info\n",
        Some(temp.path()),
        &[],
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("relative config path ok"));
    let expected_config_path = fs::canonicalize(&config_path).expect("canonical config path");
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    assert_eq!(
        parse_build_info(&requests, 1),
        build_info_output(Some(
            expected_config_path.to_str().expect("utf8 config path")
        ))
    );
}

#[test]
fn binary_build_info_reports_absolute_config_path_for_xdg_default() {
    let (base, captured) = spawn_server(vec![
        build_info_reply(),
        text_reply("xdg config path ok", 10, 3),
    ]);
    let temp = TempDir::new("xdg-config-path");
    let xdg = temp.path().join("xdg-config");
    let config_path = xdg.join("harness").join("config.json");
    write_config(&base, &config_path);
    let (code, out, err) = run_binary_with(
        &[],
        "info\n",
        None,
        &[("XDG_CONFIG_HOME", Some(xdg.to_str().expect("xdg path")))],
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("xdg config path ok"));
    let expected_config_path = fs::canonicalize(&config_path).expect("canonical config path");
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    assert_eq!(
        parse_build_info(&requests, 1),
        build_info_output(Some(
            expected_config_path.to_str().expect("utf8 config path")
        ))
    );
}

#[test]
fn binary_build_info_reports_absolute_config_path_for_home_default() {
    let (base, captured) = spawn_server(vec![
        build_info_reply(),
        text_reply("home config path ok", 10, 3),
    ]);
    let temp = TempDir::new("home-config-path");
    let home = temp.path().join("home");
    let config_path = home.join(".config").join("harness").join("config.json");
    write_config(&base, &config_path);
    let (code, out, err) = run_binary_with(
        &[],
        "info\n",
        None,
        &[
            ("XDG_CONFIG_HOME", None),
            ("HOME", Some(home.to_str().expect("home path"))),
        ],
    );
    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("home config path ok"));
    let expected_config_path = fs::canonicalize(&config_path).expect("canonical config path");
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    assert_eq!(
        parse_build_info(&requests, 1),
        build_info_output(Some(
            expected_config_path.to_str().expect("utf8 config path")
        ))
    );
}

#[test]
fn binary_piped_slash_commands_exit_zero_and_keep_clear_ansi_free() {
    let temp = TempDir::new("slash-commands");
    let config_path = temp.path().join("config.json");
    let config = Config::with_required(String::new(), "http://127.0.0.1:1/v1".to_owned())
        .validate()
        .expect("valid config");
    Config::write_atomic(&config_path, &config).expect("write config");
    let config_arg = config_path.to_str().expect("config path");

    let (code, out, err) = run_binary(&["--config", config_arg], "/clear\n/exit\n");
    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(!out.contains('\x1b'));
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));

    let (code, out, err) = run_binary(&["--config", config_arg], "  /quit  \n");
    assert_eq!(code, 0, "stderr: {err}");
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("[stats] summary"));
    assert!(out.contains("turns=0 assistant_steps=0 tool_calls=0"));
}
