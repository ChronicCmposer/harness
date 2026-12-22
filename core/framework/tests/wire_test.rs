use framework::{
    AgentError, ChatMessage, ChatRequestInput, ChatRequestSpec, EndpointConfig, ModelOptions,
    SESSION_HEADER, ToolCall, ToolChoice, ToolDefinition, USER_AGENT, build_body,
    build_chat_request, build_headers, join_url,
};
use serde_json::{Value, json};

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn config_message<T: std::fmt::Debug>(result: Result<T, AgentError>) -> String {
    match result {
        Err(AgentError::Config { message }) => message,
        other => panic!("expected config error, got {other:?}"),
    }
}

#[test]
fn request_headers_include_managed_session_and_extra_headers() {
    let mut endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    endpoint
        .extra_headers
        .push(("X-Trace".to_owned(), "trace-1".to_owned()));

    let headers = build_headers(&endpoint, Some((SESSION_HEADER, "session-123")))
        .expect("session headers");
    assert_eq!(
        headers,
        vec![
            ("Authorization".to_owned(), "Bearer secret-token".to_owned()),
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("User-Agent".to_owned(), USER_AGENT.to_owned()),
            (SESSION_HEADER.to_owned(), "session-123".to_owned()),
            ("X-Trace".to_owned(), "trace-1".to_owned()),
        ]
    );
    assert_eq!(
        header_value(&headers, "authorization"),
        Some("Bearer secret-token")
    );
    assert_eq!(
        header_value(&headers, "content-type"),
        Some("application/json")
    );
    assert_eq!(header_value(&headers, "user-agent"), Some(USER_AGENT));
    assert_eq!(
        header_value(&headers, SESSION_HEADER),
        Some("session-123")
    );
    assert_eq!(header_value(&headers, "x-trace"), Some("trace-1"));

    let custom = build_headers(&endpoint, Some(("X-Session", "custom-session")))
        .expect("custom session header");
    assert_eq!(header_value(&custom, "X-Session"), Some("custom-session"));
    assert_eq!(header_value(&custom, SESSION_HEADER), None);

    let without_session = build_headers(&endpoint, None).expect("no session header");
    assert_eq!(without_session.len(), 4);
    assert_eq!(header_value(&without_session, SESSION_HEADER), None);
}

#[test]
fn request_headers_omit_authorization_for_empty_token() {
    let mut endpoint = EndpointConfig::new("https://example.test/v1", "");
    endpoint
        .extra_headers
        .push(("X-Trace".to_owned(), "trace-1".to_owned()));

    let headers = build_headers(&endpoint, Some((SESSION_HEADER, "session-123")))
        .expect("headers without token");
    assert_eq!(header_value(&headers, "authorization"), None);
    assert_eq!(
        headers,
        vec![
            ("Content-Type".to_owned(), "application/json".to_owned()),
            ("User-Agent".to_owned(), USER_AGENT.to_owned()),
            (SESSION_HEADER.to_owned(), "session-123".to_owned()),
            ("X-Trace".to_owned(), "trace-1".to_owned()),
        ]
    );
}

#[test]
fn request_headers_reject_conflicts_and_invalid_values_without_secrets() {
    let mut endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    endpoint
        .extra_headers
        .push(("Authorization".to_owned(), "Bearer other-secret".to_owned()));
    let message = config_message(build_headers(&endpoint, None));
    assert!(!message.contains("secret-token"));
    assert!(!message.contains("other-secret"));

    for reserved in ["content-type", "User-Agent"] {
        let mut endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
        endpoint
            .extra_headers
            .push((reserved.to_owned(), "other-secret".to_owned()));
        let message = config_message(build_headers(&endpoint, None));
        assert!(!message.contains("secret-token"));
        assert!(!message.contains("other-secret"));
    }

    let endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    let message = config_message(build_headers(&endpoint, Some(("Bad Name", "value"))));
    assert!(!message.contains("secret-token"));
    assert!(!message.contains("value"));

    for value in ["line1\r\nX-Injected: yes", "line1\nline2", "nul\0byte"] {
        let message = config_message(build_headers(&endpoint, Some(("X-Session", value))));
        assert!(!message.contains("secret-token"));
        assert!(!message.contains(value));
    }

    let mut endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    endpoint
        .extra_headers
        .push(("X-Duplicate".to_owned(), "one".to_owned()));
    endpoint
        .extra_headers
        .push(("x-duplicate".to_owned(), "two".to_owned()));
    let message = config_message(build_headers(&endpoint, None));
    assert!(!message.contains("secret-token"));

    let endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    let message = config_message(build_headers(
        &endpoint,
        Some(("authorization", "Bearer other-secret")),
    ));
    assert!(!message.contains("secret-token"));
    assert!(!message.contains("other-secret"));

    let mut endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    endpoint
        .extra_headers
        .push(("X-É".to_owned(), "other-secret".to_owned()));
    let message = config_message(build_headers(&endpoint, None));
    assert!(!message.contains("secret-token"));
    assert!(!message.contains("other-secret"));

    let endpoint = EndpointConfig::new("https://example.test/v1", "secret-token");
    let message = config_message(build_headers(&endpoint, Some(("X-É", "other-secret"))));
    assert!(!message.contains("secret-token"));
    assert!(!message.contains("other-secret"));
}

#[test]
fn request_body_includes_explicit_options_tools_and_system_message() {
    let mut options = ModelOptions::new("deepseek-v4.1-flash-fast");
    options.temperature = Some(0.7);
    options.top_p = Some(0.9);
    options.max_tokens = Some(2048);
    options.reasoning_effort = Some("high".to_owned());
    options.tool_choice = ToolChoice::Function("read_file".to_owned());
    let messages = vec![
        ChatMessage::user("what is in the file?"),
        ChatMessage::assistant(
            "checking",
            Some("need the file".to_owned()),
            vec![ToolCall::function(
                "call_1",
                "read_file",
                "{\"path\":\"a.rs\"}",
            )],
        ),
        ChatMessage::tool("call_1", "contents"),
    ];
    let tools = vec![ToolDefinition::new(
        "read_file",
        "reads a file",
        json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    )];

    let body = build_body(&options, Some("be brief"), &messages, &tools).expect("request body");
    assert_eq!(body["model"], json!("deepseek-v4.1-flash-fast"));
    assert_eq!(
        body["stream_options"],
        json!({"include_usage": true})
    );
    assert_eq!(body["stream"], json!(true));
    assert_eq!(
        body["tool_choice"],
        json!({"type": "function", "function": {"name": "read_file"}})
    );
    assert_eq!(body["temperature"], json!(0.7));
    assert_eq!(body["top_p"], json!(0.9));
    assert_eq!(body["max_tokens"], json!(2048));
    assert_eq!(body["reasoning_effort"], json!("high"));
    assert_eq!(
        body["tools"],
        json!([{
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "reads a file",
                "parameters": {
                    "type": "object",
                    "properties": {"path": {"type": "string"}}
                }
            }
        }])
    );
    let wire_messages = body["messages"].as_array().expect("messages array");
    assert_eq!(wire_messages.len(), 4);
    assert_eq!(
        wire_messages[0],
        json!({"role": "system", "content": "be brief"})
    );
    assert_eq!(
        wire_messages[1],
        json!({"role": "user", "content": "what is in the file?"})
    );
    assert_eq!(wire_messages[2]["role"], json!("assistant"));
    assert_eq!(wire_messages[2]["content"], json!("checking"));
    assert_eq!(wire_messages[2]["reasoning_content"], json!("need the file"));
    assert_eq!(
        wire_messages[2]["tool_calls"],
        json!([{
            "id": "call_1",
            "type": "function",
            "function": {"name": "read_file", "arguments": "{\"path\":\"a.rs\"}"}
        }])
    );
    assert_eq!(
        wire_messages[3],
        json!({"role": "tool", "tool_call_id": "call_1", "content": "contents"})
    );
    for forbidden in [
        "prompt_cache_key",
        "store",
        "parallel_tool_calls",
        "max_completion_tokens",
    ] {
        assert!(
            body.get(forbidden).is_none(),
            "forbidden field {forbidden}"
        );
    }

    let again = build_body(&options, Some("be brief"), &messages, &tools).expect("request body");
    assert_eq!(
        serde_json::to_string(&body).expect("encode body"),
        serde_json::to_string(&again).expect("encode body")
    );
}

#[test]
fn request_body_omits_absent_options_and_prepends_system_only_when_non_empty() {
    let options = ModelOptions::new("deepseek-v4.1-flash-fast");
    let messages = vec![ChatMessage::user("hi")];
    let body = build_body(&options, None, &messages, &[]).expect("minimal body");
    assert_eq!(body["model"], json!("deepseek-v4.1-flash-fast"));
    assert_eq!(body["stream"], json!(true));
    assert_eq!(body["stream_options"], json!({"include_usage": true}));
    assert_eq!(body["tool_choice"], json!("auto"));
    assert_eq!(body["tools"], json!([]));
    assert_eq!(body["messages"], json!([{"role": "user", "content": "hi"}]));
    for absent in [
        "temperature",
        "top_p",
        "max_tokens",
        "reasoning_effort",
    ] {
        assert!(body.get(absent).is_none(), "absent field {absent}");
    }

    let empty_prompt = build_body(&options, Some(""), &messages, &[]).expect("empty prompt");
    assert_eq!(empty_prompt["messages"], body["messages"]);

    let with_prompt = build_body(&options, Some("be concise"), &messages, &[]).expect("prompt");
    assert_eq!(
        with_prompt["messages"],
        json!([
            {"role": "system", "content": "be concise"},
            {"role": "user", "content": "hi"}
        ])
    );

    let inline = [ChatMessage::system("inline"), ChatMessage::user("hi")];
    let inline_body = build_body(&options, None, &inline, &[]).expect("inline system");
    assert_eq!(
        inline_body["messages"],
        json!([
            {"role": "system", "content": "inline"},
            {"role": "user", "content": "hi"}
        ])
    );
}

#[test]
fn request_body_rejects_invalid_model_options() {
    let messages = [ChatMessage::user("hi")];

    let mut options = ModelOptions::new("model");
    options.stream = false;
    config_message(build_body(&options, None, &messages, &[]));

    let mut options = ModelOptions::new("model");
    options.temperature = Some(-0.1);
    config_message(build_body(&options, None, &messages, &[]));

    let options = ModelOptions::new("");
    config_message(build_body(&options, None, &messages, &[]));
}

#[test]
fn chat_request_spec_joins_url_and_redacts_debug_output() {
    let mut endpoint = EndpointConfig::new("https://example.test/v1/", "secret-token");
    endpoint
        .extra_headers
        .push(("X-Api-Key".to_owned(), "header-secret".to_owned()));
    let options = ModelOptions::new("model");
    let messages = [ChatMessage::user("private prompt text")];
    let spec = build_chat_request(ChatRequestInput {
        endpoint: &endpoint,
        options: &options,
        system_prompt: Some("system"),
        messages: &messages,
        tools: &[],
        session_header: Some((SESSION_HEADER, "session-123")),
    })
    .expect("chat request");

    assert_eq!(spec.url, "https://example.test/v1/chat/completions");
    assert_eq!(
        header_value(&spec.headers, "Authorization"),
        Some("Bearer secret-token")
    );
    assert_eq!(
        header_value(&spec.headers, SESSION_HEADER),
        Some("session-123")
    );
    assert_eq!(spec.body["model"], json!("model"));
    assert_eq!(spec.body["messages"][0]["content"], json!("system"));

    let rendered = format!("{spec:?}");
    assert!(!rendered.contains("secret-token"));
    assert!(!rendered.contains("header-secret"));
    assert!(!rendered.contains("private prompt text"));
    assert!(rendered.contains("Authorization"));
    assert!(rendered.contains("<redacted>"));

    assert_eq!(
        join_url("https://example.test/v1", "/chat/completions"),
        "https://example.test/v1/chat/completions"
    );
    assert_eq!(
        join_url("https://example.test/v1/", "/chat/completions"),
        "https://example.test/v1/chat/completions"
    );
    assert_eq!(
        join_url("https://example.test/v1", "chat/completions"),
        "https://example.test/v1/chat/completions"
    );
    let value: Value = spec.body.clone();
    assert_eq!(value["stream"], json!(true));

    let manual = ChatRequestSpec {
        url: "https://user:pass@example.test/v1/chat/completions".to_owned(),
        headers: vec![("Authorization".to_owned(), "Bearer manual-secret".to_owned())],
        body: json!({"messages": [{"role": "user", "content": "manual prompt"}]}),
    };
    let rendered = format!("{manual:?}");
    assert!(!rendered.contains("user:pass"));
    assert!(!rendered.contains("manual-secret"));
    assert!(!rendered.contains("manual prompt"));
    assert!(rendered.contains("<redacted>"));
}
