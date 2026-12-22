use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use framework::{
    AgentError, CancellationToken, ChatMessage, ChatRequestInput, ChatRequestSpec, EndpointConfig,
    HttpClient, HttpRequest, HttpStatusClass, ModelOptions, Observer, SESSION_HEADER, TransportKind,
    USER_AGENT, DEFAULT_BODY_EXCERPT_BYTES, build_chat_request,
};
use serde_json::{Value, json};

struct Captured {
    head: String,
    body: Vec<u8>,
}

#[derive(Default)]
struct RecordingObserver {
    events: Vec<String>,
    cancel_on_text: Option<CancellationToken>,
}

impl Observer for RecordingObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.events.push(format!("text:{delta}"));
        if let Some(token) = &self.cancel_on_text {
            token.cancel();
        }
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.events.push(format!("reasoning:{delta}"));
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

fn read_request(stream: &mut TcpStream) -> Captured {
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
            return Captured { head, body };
        }
        match stream.read(&mut temp) {
            Ok(0) | Err(_) => {
                return Captured {
                    head: String::from_utf8_lossy(&buffer).to_string(),
                    body: Vec::new(),
                };
            }
            Ok(read) => buffer.extend_from_slice(&temp[..read]),
        }
    }
}

fn write_head(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(&str, &str)],
    content_length: Option<usize>,
) {
    let mut output = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    if let Some(length) = content_length {
        output.push_str(&format!("Content-Length: {length}\r\n"));
    }
    for (name, value) in headers {
        output.push_str(&format!("{name}: {value}\r\n"));
    }
    output.push_str("\r\n");
    let _ = stream.write_all(output.as_bytes());
    let _ = stream.flush();
}

fn write_response(stream: &mut TcpStream, status: &str, headers: &[(&str, &str)], body: &[u8]) {
    write_head(stream, status, headers, Some(body.len()));
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_chunked(
    stream: &mut TcpStream,
    status: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    chunk_size: usize,
    delay: Duration,
) {
    write_head(stream, status, headers, Some(body.len()));
    for chunk in body.chunks(chunk_size) {
        if stream.write_all(chunk).is_err() {
            return;
        }
        let _ = stream.flush();
        if !delay.is_zero() {
            thread::sleep(delay);
        }
    }
}

fn serve_once<F>(handler: F) -> (String, thread::JoinHandle<Captured>)
where
    F: FnOnce(&Captured, &mut TcpStream) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let address = listener.local_addr().expect("local addr");
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let captured = read_request(&mut stream);
        handler(&captured, &mut stream);
        let _ = stream.shutdown(SocketShutdown::Write);
        captured
    });
    (format!("http://{address}"), handle)
}

fn sse_line(value: Value) -> String {
    format!("data: {value}\n\n")
}

fn chat_spec(endpoint: &EndpointConfig, session: Option<(&str, &str)>) -> ChatRequestSpec {
    let options = ModelOptions::new("deepseek-v4.1-flash");
    let messages = [ChatMessage::user("hello")];
    build_chat_request(ChatRequestInput {
        endpoint,
        options: &options,
        system_prompt: Some("system prompt"),
        messages: &messages,
        tools: &[],
        session_header: session,
    })
    .expect("chat request spec")
}

fn stream_until_disconnect(stream: &mut TcpStream) {
    let mut buffer = [0u8; 64];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

#[test]
fn streaming_chat_assembles_sse_and_sends_request_contract() {
    let events = [
        ": keepalive\n\n".to_owned(),
        sse_line(json!({
            "id": "chatcmpl-1",
            "model": "deepseek-v4.1-flash",
            "choices": [{"index": 0, "delta": {"reasoning_content": "think "}}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {"content": "Hel"}}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {"content": "lo"}}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]
        })),
        sse_line(json!({
            "choices": [],
            "usage": {
                "prompt_tokens": 3,
                "completion_tokens": 2,
                "total_tokens": 5,
                "completion_tokens_details": {"reasoning_tokens": 1}
            }
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();
    let (base, server) = serve_once(move |_captured, stream| {
        write_chunked(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            events.as_bytes(),
            17,
            Duration::from_millis(2),
        );
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, Some((SESSION_HEADER, "session-1")));
    let client = HttpClient::new().expect("client");
    let mut observer = RecordingObserver::default();
    let outcome = client
        .stream_chat(&spec, &endpoint, &CancellationToken::new(), &mut observer)
        .expect("stream outcome");
    assert_eq!(outcome.message.content, "Hello");
    assert_eq!(outcome.message.reasoning_content.as_deref(), Some("think "));
    assert!(outcome.message.tool_calls.is_empty());
    assert_eq!(outcome.metadata.response_id.as_deref(), Some("chatcmpl-1"));
    assert_eq!(outcome.metadata.model.as_deref(), Some("deepseek-v4.1-flash"));
    assert_eq!(outcome.metadata.finish_reason.as_deref(), Some("stop"));
    assert_eq!(outcome.metadata.usage.prompt_tokens, 3);
    assert_eq!(outcome.metadata.usage.completion_tokens, 2);
    assert_eq!(outcome.metadata.usage.total_tokens, 5);
    assert_eq!(outcome.metadata.usage.reasoning_tokens, 1);
    assert_eq!(
        observer.events,
        vec!["reasoning:think ", "text:Hel", "text:lo"]
    );

    let captured = server.join().expect("server");
    assert!(captured.head.starts_with("POST /v1/chat/completions HTTP/1.1"));
    let head = captured.head.to_ascii_lowercase();
    assert!(head.contains("authorization: bearer secret-token"));
    assert!(head.contains("content-type: application/json"));
    assert!(head.contains(&format!("user-agent: {}", USER_AGENT).to_ascii_lowercase()));
    assert!(head.contains("x-opencode-session: session-1"));
    let body: Value = serde_json::from_slice(&captured.body).expect("request JSON");
    assert_eq!(body["model"], "deepseek-v4.1-flash");
    assert_eq!(body["stream"], true);
    assert_eq!(body["stream_options"]["include_usage"], true);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][0]["content"], "system prompt");
    assert_eq!(body["messages"][1]["role"], "user");
    assert_eq!(body["messages"][1]["content"], "hello");
}

#[test]
fn streaming_chat_with_empty_token_omits_authorization_header() {
    let events = [
        sse_line(json!({
            "choices": [{"index": 0, "delta": {"content": "ok"}}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();
    let (base, server) = serve_once(move |_captured, stream| {
        write_response(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            events.as_bytes(),
        );
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let outcome = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect("stream outcome");
    assert_eq!(outcome.message.content, "ok");

    let captured = server.join().expect("server");
    let head = captured.head.to_ascii_lowercase();
    assert!(!head.contains("authorization:"));
    assert!(head.contains("content-type: application/json"));
    assert!(head.contains(&format!("user-agent: {}", USER_AGENT).to_ascii_lowercase()));
}

#[test]
fn http_rate_limit_error_maps_metadata_and_redacts_secrets() {
    let (base, server) = serve_once(|_captured, stream| {
        let body = json!({
            "error": "rate limited for secret-token and header-secret-value",
            "url": "https://user:pass@example.test/v1"
        })
        .to_string();
        write_response(
            stream,
            "429 Too Many Requests",
            &[
                ("Retry-After", "2"),
                ("Retry-After-Ms", "1500"),
                ("x-opencode-log-id", "log-abc"),
                ("Content-Type", "application/json"),
            ],
            body.as_bytes(),
        );
    });
    let mut endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    endpoint
        .extra_headers
        .push(("X-Api-Key".to_owned(), "header-secret-value".to_owned()));
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("HTTP error");
    match &error {
        AgentError::Http {
            status,
            class,
            retry_after,
            retry_after_ms,
            log_id,
            body_excerpt,
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*class, HttpStatusClass::RateLimited);
            assert_eq!(retry_after.as_deref(), Some("2"));
            assert_eq!(retry_after_ms.as_deref(), Some("1500"));
            assert_eq!(log_id.as_deref(), Some("log-abc"));
            let excerpt = body_excerpt.as_ref().expect("body excerpt");
            assert!(excerpt.contains("***"));
            assert!(!excerpt.contains("secret-token"));
            assert!(!excerpt.contains("header-secret-value"));
            assert!(!excerpt.contains("user:pass"));
            assert!(excerpt.contains("https://example.test/v1"));
        }
        other => panic!("expected HTTP error, got {other:?}"),
    }
    let rendered = format!("{error} {error:?}");
    assert!(rendered.contains("HTTP 429"));
    assert!(rendered.contains("rate-limited"));
    assert!(rendered.contains("retry-after: 2"));
    assert!(rendered.contains("retry-after-ms: 1500"));
    assert!(rendered.contains("log-abc"));
    assert!(!rendered.contains("secret-token"));
    assert!(!rendered.contains("header-secret-value"));
    assert!(!rendered.contains("user:pass"));
    let captured = server.join().expect("server");
    assert!(captured.head.starts_with("POST /v1/chat/completions HTTP/1.1"));
}

#[test]
fn http_server_error_maps_server_error_class() {
    let (base, server) = serve_once(|_captured, stream| {
        write_response(
            stream,
            "503 Service Unavailable",
            &[("Retry-After-Ms", "250")],
            b"upstream down",
        );
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("HTTP error");
    match &error {
        AgentError::Http {
            status,
            class,
            retry_after,
            retry_after_ms,
            log_id,
            body_excerpt,
        } => {
            assert_eq!(*status, 503);
            assert_eq!(*class, HttpStatusClass::ServerError);
            assert_eq!(*retry_after, None);
            assert_eq!(retry_after_ms.as_deref(), Some("250"));
            assert_eq!(*log_id, None);
            assert_eq!(body_excerpt.as_deref(), Some("upstream down"));
        }
        other => panic!("expected HTTP error, got {other:?}"),
    }
    let _ = server.join();
}

#[test]
fn http_error_body_excerpt_is_bounded_redacted_and_marked() {
    let secret = "sk-super-secret-token-value-1234567890";
    let (base, server) = serve_once(move |_captured, stream| {
        let body = format!(
            "token={secret} url=https://user:pass@example.test/v1 {}",
            "x".repeat(DEFAULT_BODY_EXCERPT_BYTES + 500)
        );
        write_response(stream, "500 Internal Server Error", &[], body.as_bytes());
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), secret);
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("HTTP error");
    let AgentError::Http { body_excerpt, .. } = &error else {
        panic!("expected HTTP error, got {error:?}");
    };
    let excerpt = body_excerpt.as_ref().expect("body excerpt");
    assert!(excerpt.ends_with("…<truncated>"));
    assert!(excerpt.len() <= DEFAULT_BODY_EXCERPT_BYTES + "…<truncated>".len());
    assert!(excerpt.contains("***"));
    assert!(!excerpt.contains(secret));
    assert!(!excerpt.contains("user:pass"));
    assert!(excerpt.contains("https://example.test/v1"));
    let rendered = format!("{error} {error:?}");
    assert!(!rendered.contains(secret));
    let _ = server.join();
}

#[test]
fn http_error_excerpt_redacts_secret_crossing_truncation_boundary() {
    let secret = "boundary-secret-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let padding = DEFAULT_BODY_EXCERPT_BYTES - 6;
    let (base, server) = serve_once(move |_captured, stream| {
        let body = format!("{}{}{}", "x".repeat(padding), secret, "y".repeat(200));
        write_response(stream, "502 Bad Gateway", &[], body.as_bytes());
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), secret);
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("HTTP error");
    let AgentError::Http { body_excerpt, .. } = &error else {
        panic!("expected HTTP error, got {error:?}");
    };
    let excerpt = body_excerpt.as_ref().expect("body excerpt");
    assert!(excerpt.contains("***"));
    assert!(!excerpt.contains("boundary-secret"));
    assert!(!excerpt.contains(&secret[..10]));
    assert!(excerpt.ends_with("…<truncated>"));
    assert!(excerpt.len() <= DEFAULT_BODY_EXCERPT_BYTES + "…<truncated>".len());
    let _ = server.join();
}

#[test]
fn http_error_excerpt_redacts_url_userinfo_crossing_truncation_boundary() {
    let userinfo = "u".repeat(200);
    let (base, server) = serve_once(move |_captured, stream| {
        let body = format!(
            "{}{}",
            "x".repeat(DEFAULT_BODY_EXCERPT_BYTES - 96),
            format!("https://{userinfo}:pass@example.test/v1 {}", "y".repeat(200))
        );
        write_response(stream, "500 Internal Server Error", &[], body.as_bytes());
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("HTTP error");
    let AgentError::Http { body_excerpt, .. } = &error else {
        panic!("expected HTTP error, got {error:?}");
    };
    let excerpt = body_excerpt.as_ref().expect("body excerpt");
    assert!(!excerpt.contains("uuuuuuuuuuuuuuuuuuuu"));
    assert!(!excerpt.contains(":pass@"));
    assert!(excerpt.contains("https://example.test/v1"));
    assert!(excerpt.ends_with("…<truncated>"));
    let _ = server.join();
}

#[test]
fn protocol_error_from_assembler_redacts_secrets() {
    let (base, server) = serve_once(|_captured, stream| {
        let body = [
            sse_line(json!({
                "choices": [{"index": 0, "delta": {"tool_calls": [{
                    "index": 0,
                    "id": "secret-token",
                    "type": "function",
                    "function": {"name": "one", "arguments": "{}"}
                }]}}]
            })),
            sse_line(json!({
                "choices": [{"index": 0, "delta": {"tool_calls": [{
                    "index": 1,
                    "id": "secret-token",
                    "type": "function",
                    "function": {"name": "two", "arguments": "{}"}
                }]}, "finish_reason": "tool_calls"}]
            })),
            "data: [DONE]\n\n".to_owned(),
        ]
        .concat();
        write_response(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            body.as_bytes(),
        );
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("protocol error");
    match error {
        AgentError::Protocol { message } => {
            assert!(message.contains("duplicate tool call id"));
            assert!(message.contains("***"));
            assert!(!message.contains("secret-token"));
        }
        other => panic!("expected protocol error, got {other:?}"),
    }
    let _ = server.join();
}

#[test]
fn truncated_sse_stream_is_protocol_error() {
    let (base, server) = serve_once(|_captured, stream| {
        let body = sse_line(json!({
            "choices": [{"index": 0, "delta": {"content": "partial"}}]
        }));
        write_response(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            body.as_bytes(),
        );
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("protocol error");
    match error {
        AgentError::Protocol { message } => {
            assert!(message.contains("[DONE]"));
            assert!(!message.contains("secret-token"));
        }
        other => panic!("expected protocol error, got {other:?}"),
    }
    let _ = server.join();
}

#[test]
fn malformed_sse_event_is_protocol_error() {
    let (base, server) = serve_once(|_captured, stream| {
        let body = "data: not-json\n\ndata: [DONE]\n\n";
        write_response(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            body.as_bytes(),
        );
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("protocol error");
    match error {
        AgentError::Protocol { message } => {
            assert!(message.contains("invalid JSON"));
            assert!(!message.contains("secret-token"));
        }
        other => panic!("expected protocol error, got {other:?}"),
    }
    let _ = server.join();
}

#[test]
fn connection_refused_is_connect_transport_error() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    drop(listener);
    let endpoint = EndpointConfig::new(format!("http://{address}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("connect error");
    match &error {
        AgentError::Transport { kind, message } => {
            assert_eq!(*kind, TransportKind::Connect);
            assert!(!message.contains("secret-token"));
        }
        other => panic!("expected transport error, got {other:?}"),
    }
    let rendered = format!("{error} {error:?}");
    assert!(!rendered.contains("secret-token"));
}

#[test]
fn stalled_response_times_out_with_read_timeout() {
    let (base, server) = serve_once(|_captured, stream| {
        stream_until_disconnect(stream);
    });
    let mut endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    endpoint.read_timeout_ms = 1_000;
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let error = client
        .stream_chat(
            &spec,
            &endpoint,
            &CancellationToken::new(),
            &mut RecordingObserver::default(),
        )
        .expect_err("timeout");
    match &error {
        AgentError::Transport { kind, message } => {
            assert_eq!(*kind, TransportKind::Timeout);
            assert!(!message.contains("secret-token"));
        }
        other => panic!("expected timeout transport error, got {other:?}"),
    }
    let _ = server.join();
}

#[test]
fn pre_cancelled_token_returns_cancelled_without_network() {
    let endpoint = EndpointConfig::new("http://127.0.0.1:1/v1", "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let token = CancellationToken::new();
    token.cancel();
    let error = client
        .stream_chat(&spec, &endpoint, &token, &mut RecordingObserver::default())
        .expect_err("cancelled");
    assert!(matches!(error, AgentError::Cancelled));
}

#[test]
fn cancellation_during_streaming_aborts_promptly() {
    let (base, server) = serve_once(|_captured, stream| {
        write_head(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            Some(10_000),
        );
        let first = sse_line(json!({
            "choices": [{"index": 0, "delta": {"content": "first"}}]
        }));
        if stream.write_all(first.as_bytes()).is_err() {
            return;
        }
        let _ = stream.flush();
        stream_until_disconnect(stream);
    });
    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let token = CancellationToken::new();
    let mut observer = RecordingObserver {
        events: Vec::new(),
        cancel_on_text: Some(token.clone()),
    };
    let error = client
        .stream_chat(&spec, &endpoint, &token, &mut observer)
        .expect_err("cancelled");
    assert!(matches!(error, AgentError::Cancelled));
    assert_eq!(observer.events, vec!["text:first"]);
    let _ = server.join();
}

#[test]
fn cancellation_from_another_thread_aborts_stalled_stream() {
    let (seen_tx, seen_rx) = mpsc::channel();
    let (base, server) = serve_once(move |_captured, stream| {
        write_head(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            Some(10_000),
        );
        seen_tx.send(()).expect("signal request received");
        stream_until_disconnect(stream);
    });
    let mut endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    endpoint.read_timeout_ms = 5_000;
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let token = CancellationToken::new();
    let cancelling = token.clone();
    let started = thread::spawn(move || {
        let mut observer = RecordingObserver::default();
        let result = client.stream_chat(&spec, &endpoint, &token, &mut observer);
        result.map(|_| ())
    });
    seen_rx.recv().expect("request received");
    let canceller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        cancelling.cancel();
    });
    let result = started.join().expect("stream thread");
    let error = result.expect_err("cancelled");
    assert!(matches!(error, AgentError::Cancelled));
    canceller.join().expect("canceller");
    let _ = server.join();
}

#[test]
fn transport_rejects_invalid_urls_and_headers_without_echoing_values() {
    let endpoint = EndpointConfig::new("http://127.0.0.1:1/v1", "secret-token");
    let client = HttpClient::new().expect("client");
    for url in [
        "ftp://example.test/v1/chat/completions",
        "https://user:pass@example.test/v1/chat/completions",
        "http:///v1/chat/completions",
        "example.test/v1/chat/completions",
    ] {
        let mut spec = chat_spec(&endpoint, None);
        spec.url = url.to_owned();
        let error = client
            .stream_chat(
                &spec,
                &endpoint,
                &CancellationToken::new(),
                &mut RecordingObserver::default(),
            )
            .expect_err("invalid URL");
        match error {
            AgentError::Config { message } => {
                assert!(!message.contains("user:pass"));
                assert!(!message.contains("secret-token"));
            }
            other => panic!("expected config error, got {other:?}"),
        }
    }
    for (name, value) in [
        ("Bad Name", "value-secret"),
        ("X-Test", "line1\r\nX-Injected: yes"),
        ("", "value-secret"),
    ] {
        let mut spec = chat_spec(&endpoint, None);
        spec.headers
            .push((name.to_owned(), value.to_owned()));
        let error = client
            .stream_chat(
                &spec,
                &endpoint,
                &CancellationToken::new(),
                &mut RecordingObserver::default(),
            )
            .expect_err("invalid header");
        match error {
            AgentError::Config { message } => {
                assert!(!message.contains("value-secret"));
                assert!(!message.contains("X-Injected"));
            }
            other => panic!("expected config error, got {other:?}"),
        }
    }
}

#[test]
fn send_captures_status_headers_and_truncates_body() {
    let (base, server) = serve_once(|_captured, stream| {
        write_response(
            stream,
            "201 Created",
            &[("X-Custom", "Value")],
            b"0123456789",
        );
    });
    let client = HttpClient::new().expect("client");
    let request = HttpRequest {
        max_body_bytes: 5,
        ..HttpRequest::post(format!("{base}/submit"), b"abc".to_vec())
    };
    let response = client.send(&request).expect("response");
    assert_eq!(response.status, 201);
    assert_eq!(response.header("x-custom"), Some("Value"));
    assert_eq!(response.body, b"01234");
    assert!(response.truncated);
    let captured = server.join().expect("server");
    assert!(captured.head.starts_with("POST /submit HTTP/1.1"));
    assert_eq!(captured.body, b"abc");
}

#[test]
fn http_request_debug_redacts_url_headers_and_body() {
    let request = HttpRequest {
        url: "https://user:pass@example.test/v1/chat/completions".to_owned(),
        headers: vec![(
            "Authorization".to_owned(),
            "Bearer token-secret".to_owned(),
        )],
        body: b"body-secret".to_vec(),
        ..HttpRequest::post("https://placeholder.test", Vec::<u8>::new())
    };
    let debug = format!("{request:?}");
    assert!(!debug.contains("user:pass"));
    assert!(!debug.contains("token-secret"));
    assert!(!debug.contains("body-secret"));
    assert!(debug.contains("https://example.test/v1/chat/completions"));
    assert!(debug.contains("<redacted>"));
}

struct ChunkSignalObserver {
    events: Vec<String>,
    chunk_tx: mpsc::Sender<()>,
}

impl Observer for ChunkSignalObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.events.push(format!("text:{delta}"));
        let _ = self.chunk_tx.send(());
    }
}

#[test]
fn cancel_from_another_thread_after_chunk_returns_cancelled_and_closes_connection() {
    let (chunk_tx, chunk_rx) = mpsc::channel();
    let (disconnect_tx, disconnect_rx) = mpsc::channel();
    let (base, server) = serve_once(move |_captured, stream| {
        write_head(
            stream,
            "200 OK",
            &[("Content-Type", "text/event-stream")],
            Some(10_000),
        );
        let first = sse_line(json!({
            "choices": [{"index": 0, "delta": {"content": "first"}}]
        }));
        if stream.write_all(first.as_bytes()).is_err() {
            return;
        }
        let _ = stream.flush();
        stream_until_disconnect(stream);
        let _ = disconnect_tx.send(());
    });
    let mut endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    endpoint.read_timeout_ms = 10_000;
    let spec = chat_spec(&endpoint, None);
    let client = HttpClient::new().expect("client");
    let token = CancellationToken::new();
    let cancelling = token.clone();
    let stream_thread = thread::spawn(move || {
        let mut observer = ChunkSignalObserver {
            events: Vec::new(),
            chunk_tx,
        };
        let result = client.stream_chat(&spec, &endpoint, &token, &mut observer);
        (result, observer.events)
    });
    chunk_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("first chunk observed");
    let started = std::time::Instant::now();
    cancelling.cancel();
    let (result, events) = stream_thread.join().expect("stream thread");
    let elapsed = started.elapsed();
    let error = result.expect_err("cancelled transfer");
    assert!(matches!(error, AgentError::Cancelled));
    assert_eq!(events, vec!["text:first"]);
    assert!(elapsed < Duration::from_secs(2), "cancellation took {elapsed:?}");
    disconnect_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("connection closed promptly");
    let _ = server.join();
}
