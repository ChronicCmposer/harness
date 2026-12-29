use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use example_plugin::{ExamplePlugin, HostState};
use framework::{
    Agent, AgentConfig, AgentError, AssistantMessage, CancellationToken, ChatMessage, ContextBudget,
    ContextPruning, ConversationHistory, EndpointConfig, HttpStatusClass, ModelOptions, Observer,
    PendingToolCall, PromptInput, PromptTokenCounter, SESSION_HEADER, StepNotification,
    StepNotificationSource, SyntheticEvent, TemplateOptions, TokenCounter, Tool, ToolCall,
    ToolDecision, ToolDefinition, ToolPolicy, ToolRegistry, ToolResult, TurnMetadata,
    deepseek_exact_prompt_counter,
};
use serde_json::{Value, json};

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
    delay: Duration,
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
            chunk_size: 24,
            delay: Duration::ZERO,
        }
    }

    fn sse_raw(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: "200 OK",
            content_type: Some("text/event-stream"),
            body: body.into(),
            chunk_size: 24,
            delay: Duration::ZERO,
        }
    }

    fn status(status: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type: Some("application/json"),
            body: body.into(),
            chunk_size: 24,
            delay: Duration::ZERO,
        }
    }

    fn with_chunks(mut self, chunk_size: usize, delay: Duration) -> Self {
        self.chunk_size = chunk_size;
        self.delay = delay;
        self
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
            if !self.delay.is_zero() {
                thread::sleep(self.delay);
            }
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

fn spawn_server(
    replies: Vec<ResponseSpec>,
) -> (String, Arc<Mutex<Vec<CapturedRequest>>>) {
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

fn config_for(base_url: &str, model: &str, system_prompt: &str) -> AgentConfig {
    let endpoint = EndpointConfig::new(format!("{base_url}/v1"), "secret-token");
    AgentConfig::new(endpoint, ModelOptions::new(model)).with_system_prompt(system_prompt)
}

fn generous_budget() -> ContextBudget {
    ContextBudget::new(100_000, 1_000)
}

fn registry_with_plugin(prefix: &str) -> (ToolRegistry, Arc<HostState>) {
    let plugin = ExamplePlugin::new(prefix);
    let host = plugin.host();
    let mut registry = ToolRegistry::new();
    plugin.install(&mut registry).expect("install plugin");
    (registry, host)
}

fn collect_definitions(registry: &ToolRegistry) -> Vec<ToolDefinition> {
    registry
        .names()
        .into_iter()
        .filter_map(|name| registry.get(name))
        .map(|tool| ToolDefinition::new(tool.name(), tool.description(), tool.parameters()))
        .collect()
}

fn event_log() -> Arc<Mutex<Vec<String>>> {
    Arc::new(Mutex::new(Vec::new()))
}

struct TestObserver {
    events: Arc<Mutex<Vec<String>>>,
    cancel_on_text: Option<CancellationToken>,
    cancel_on_tool_start: Option<CancellationToken>,
    cancel_after_tool_finish: Option<CancellationToken>,
}

impl TestObserver {
    fn new(events: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            events,
            cancel_on_text: None,
            cancel_on_tool_start: None,
            cancel_after_tool_finish: None,
        }
    }

    fn cancel_on_text(mut self, token: CancellationToken) -> Self {
        self.cancel_on_text = Some(token);
        self
    }

    fn cancel_on_tool_start(mut self, token: CancellationToken) -> Self {
        self.cancel_on_tool_start = Some(token);
        self
    }

    fn cancel_after_tool_finish(mut self, token: CancellationToken) -> Self {
        self.cancel_after_tool_finish = Some(token);
        self
    }

    fn push(&self, event: String) {
        self.events.lock().expect("events lock").push(event);
    }
}

impl Observer for TestObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.push(format!("text:{delta}"));
        if let Some(token) = &self.cancel_on_text {
            token.cancel();
        }
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.push(format!("reasoning:{delta}"));
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        self.push(format!("tool-start:{}:{}:{}", call.index, call.id, call.name));
        if let Some(token) = &self.cancel_on_tool_start {
            token.cancel();
        }
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        self.push(format!(
            "tool-finish:{}:{}:{}",
            call.index, result.content, result.is_error
        ));
        if let Some(token) = &self.cancel_after_tool_finish {
            token.cancel();
        }
    }

    fn on_turn_finished(&mut self, metadata: &TurnMetadata) {
        self.push(format!(
            "turn-finished:{}",
            metadata.finish_reason.as_deref().unwrap_or("none")
        ));
    }

    fn on_context_pruned(&mut self, pruning: &ContextPruning) {
        self.push(format!(
            "pruned:{}:{}",
            pruning.omitted_turns, pruning.omitted_tokens
        ));
    }

    fn on_notification(&mut self, event: &SyntheticEvent) {
        self.push(format!("notification:{}:{}", event.id(), event.text()));
    }
}

struct ScriptedPolicy {
    decisions: VecDeque<ToolDecision>,
    seen: Arc<Mutex<Vec<String>>>,
}

impl ScriptedPolicy {
    fn new(decisions: Vec<ToolDecision>, seen: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            decisions: decisions.into(),
            seen,
        }
    }
}

impl ToolPolicy for ScriptedPolicy {
    fn decide(&mut self, call: &PendingToolCall) -> ToolDecision {
        self.seen.lock().expect("policy lock").push(format!(
            "{}:{}:{}",
            call.index, call.id, call.name
        ));
        self.decisions.pop_front().unwrap_or(ToolDecision::Allow)
    }
}

struct CancellingPolicy {
    token: CancellationToken,
    seen: Arc<Mutex<Vec<String>>>,
}

impl ToolPolicy for CancellingPolicy {
    fn decide(&mut self, call: &PendingToolCall) -> ToolDecision {
        self.seen.lock().expect("policy lock").push(format!(
            "{}:{}:{}",
            call.index, call.id, call.name
        ));
        self.token.cancel();
        ToolDecision::Allow
    }
}

struct HugeCounter;

impl TokenCounter for HugeCounter {
    fn count_tokens(&self, _text: &str) -> usize {
        1_000_000
    }
}

fn assistant_message(content: &str, tool_calls: Vec<ToolCall>) -> AssistantMessage {
    AssistantMessage {
        content: content.to_owned(),
        reasoning_content: None,
        tool_calls,
    }
}

fn count_history_tokens(
    counter: &dyn PromptTokenCounter,
    history: &ConversationHistory,
    tools: &[ToolDefinition],
) -> usize {
    let input = PromptInput {
        system_prompt: None,
        messages: history.messages(),
        tools: tools.to_vec(),
        template: TemplateOptions::default(),
    };
    counter.count_prompt_tokens(&input).expect("prompt tokens")
}

#[test]
fn agents_generate_one_session_header_by_default_and_keep_it_across_requests() {
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(text_events("first reply", "stop")),
        ResponseSpec::sse(text_events("second reply", "stop")),
        ResponseSpec::sse(text_events("other reply", "stop")),
    ]);
    let mut first_agent = Agent::builder(
        config_for(&base, "deepseek-v4.1-flash", "You are helpful."),
        generous_budget(),
    )
    .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
    .build()
    .expect("build first agent");
    first_agent.run_turn("first").expect("first turn");
    first_agent.run_turn("second").expect("second turn");
    let mut second_agent = Agent::builder(
        config_for(&base, "deepseek-v4.1-flash", "You are helpful."),
        generous_budget(),
    )
    .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
    .build()
    .expect("build second agent");
    second_agent.run_turn("third").expect("third turn");

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    let header_values: Vec<String> = requests
        .iter()
        .map(|request| {
            request
                .head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case(SESSION_HEADER)
                        .then(|| value.trim().to_owned())
                })
                .expect("session header")
        })
        .collect();
    assert_eq!(header_values[0], header_values[1]);
    assert_ne!(header_values[0], header_values[2]);
    for value in &header_values {
        assert!(value.starts_with("ses_") && value.len() == 36);
        assert!(value[4..].bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
}

#[test]
fn initial_context_is_sent_before_history_and_not_stored_as_turn() {
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("hello", "stop"))]);
    let config = config_for(&base, "deepseek-v4.1-flash", "You are helpful.")
        .with_initial_context("startup context");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("build agent");
    let report = agent.run_turn("hi").expect("turn");
    assert_eq!(report.outcome.message.content, "hello");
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
    drop(requests);
    assert_eq!(agent.history().turn_count(), 1);
    assert_eq!(agent.history().turns()[0].user_content(), "hi");
    assert!(agent.history().messages().iter().all(|message| match message {
        ChatMessage::User { content } => content != "startup context",
        _ => true,
    }));
}

#[test]
fn initial_context_overflow_fails_build_with_config_error() {
    let initial_text = "x".repeat(10_000);
    let config = config_for("http://127.0.0.1:1", "unknown-model", "")
        .with_initial_context(initial_text.clone());
    let budget = ContextBudget::new(200, 20).with_safety_margin_tokens(1);
    let error = Agent::builder(config, budget)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect_err("initial context overflow rejected");
    match error {
        AgentError::Config { message } => {
            assert!(message.contains("initial context requires"));
            assert!(!message.contains(&initial_text));
        }
        other => panic!("expected config error, got {other:?}"),
    }
}

#[test]
fn agent_runs_multi_turn_tool_use_with_observer_and_wire_contract() {
    let mut first_events = vec![json!({
        "id": "resp-1",
        "model": "deepseek-v4.1-flash",
        "choices": [{"index": 0, "delta": {"reasoning_content": "plan"}}]
    })];
    first_events.push(json!({
        "choices": [{"index": 0, "delta": {"content": "calling"}}]
    }));
    first_events.extend(tool_call_events(&[(
        "call_1",
        "example_greet",
        "{\"name\":\"Ada\"}",
    )]));
    first_events.push(usage_event(10, 3));
    let mut second_events = vec![
        json!({
            "id": "resp-2",
            "model": "deepseek-v4.1-flash",
            "choices": [{"index": 0, "delta": {"content": "first turn done"}}]
        }),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
    ];
    second_events.push(usage_event(20, 5));
    let mut third_events = text_events("second turn done", "stop");
    third_events.push(usage_event(30, 7));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
        ResponseSpec::sse(third_events),
    ]);
    let (registry, host) = registry_with_plugin("hello");
    let events = event_log();
    let policy_seen = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "You are helpful.");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), Arc::clone(&policy_seen)))
        .with_session_header("x-opencode-session", "session-abc")
        .with_max_tool_rounds(4)
        .build()
        .expect("build agent");

    let first_report = agent.run_turn("first question").expect("first turn");
    assert_eq!(first_report.outcome.message.content, "first turn done");
    assert_eq!(first_report.outcome.metadata.response_id.as_deref(), Some("resp-2"));
    assert_eq!(
        first_report.outcome.metadata.model.as_deref(),
        Some("deepseek-v4.1-flash")
    );
    assert_eq!(first_report.outcome.metadata.finish_reason.as_deref(), Some("stop"));
    assert_eq!(first_report.model_requests, 2);
    assert_eq!(first_report.tool_rounds, 1);
    assert_eq!(first_report.tool_calls_handled, 1);
    assert_eq!(first_report.usage.prompt_tokens, 30);
    assert_eq!(first_report.usage.completion_tokens, 8);
    assert_eq!(first_report.usage.total_tokens, 38);
    assert_eq!(first_report.pruning, ContextPruning::default());

    let second_report = agent.run_turn("second question").expect("second turn");
    assert_eq!(second_report.outcome.message.content, "second turn done");
    assert_eq!(second_report.model_requests, 1);
    assert_eq!(second_report.tool_rounds, 0);
    assert_eq!(second_report.tool_calls_handled, 0);
    assert_eq!(second_report.usage.prompt_tokens, 30);
    assert_eq!(second_report.usage.completion_tokens, 7);
    assert_eq!(second_report.usage.total_tokens, 37);

    assert_eq!(host.call_count(), 1);
    assert_eq!(agent.completed_turns(), 2);
    assert_eq!(agent.history().turn_count(), 2);
    assert_eq!(agent.usage().prompt_tokens, 60);
    assert_eq!(agent.usage().completion_tokens, 15);
    assert_eq!(agent.usage().total_tokens, 75);
    assert_eq!(agent.config().model.model, "deepseek-v4.1-flash");
    assert_eq!(agent.budget().context_window_tokens, 100_000);
    assert_eq!(agent.max_tool_rounds(), 4);
    assert_eq!(agent.tool_definitions().len(), 1);
    assert_eq!(agent.registry().names(), vec!["example_greet"]);
    assert!(!agent.is_cancelled());
    assert!(!agent.cancellation_token().is_cancelled());
    assert!(format!("{agent:?}").contains("completed_turns"));

    let history = agent.history();
    let first_turn = &history.turns()[0];
    assert_eq!(first_turn.user_content(), "first question");
    assert_eq!(first_turn.steps().len(), 2);
    assert_eq!(first_turn.steps()[0].assistant().content, "calling");
    assert_eq!(first_turn.steps()[0].assistant().tool_calls.len(), 1);
    assert_eq!(first_turn.steps()[0].tool_results().len(), 1);
    assert_eq!(first_turn.steps()[0].tool_results()[0].tool_call_id, "call_1");
    assert_eq!(
        first_turn.steps()[0].tool_results()[0].content,
        "hello Ada (call 1)"
    );
    assert_eq!(first_turn.steps()[1].assistant().content, "first turn done");
    let second_turn = &history.turns()[1];
    assert_eq!(second_turn.user_content(), "second question");
    assert_eq!(second_turn.steps()[0].assistant().content, "second turn done");

    let expected_events = vec![
        "pruned:0:0".to_owned(),
        "reasoning:plan".to_owned(),
        "text:calling".to_owned(),
        "turn-finished:tool_calls".to_owned(),
        "tool-start:0:call_1:example_greet".to_owned(),
        "tool-finish:0:hello Ada (call 1):false".to_owned(),
        "pruned:0:0".to_owned(),
        "text:first turn done".to_owned(),
        "turn-finished:stop".to_owned(),
        "pruned:0:0".to_owned(),
        "text:second turn done".to_owned(),
        "turn-finished:stop".to_owned(),
    ];
    assert_eq!(*events.lock().expect("events lock"), expected_events);
    assert_eq!(
        *policy_seen.lock().expect("policy lock"),
        vec!["0:call_1:example_greet".to_owned()]
    );

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    assert!(requests[0].head.contains("Authorization: Bearer secret-token"));
    assert!(requests[0]
        .head
        .to_ascii_lowercase()
        .contains("x-opencode-session: session-abc"));
    let first_body = requests[0].json();
    assert_eq!(first_body["model"], "deepseek-v4.1-flash");
    assert_eq!(first_body["stream"], true);
    assert_eq!(first_body["stream_options"]["include_usage"], true);
    let first_messages = first_body["messages"].as_array().expect("messages");
    assert_eq!(first_messages.len(), 2);
    assert_eq!(first_messages[0]["role"], "system");
    assert_eq!(first_messages[0]["content"], "You are helpful.");
    assert_eq!(first_messages[1]["role"], "user");
    assert_eq!(first_messages[1]["content"], "first question");
    let first_tools = first_body["tools"].as_array().expect("tools");
    assert_eq!(first_tools.len(), 1);
    assert_eq!(first_tools[0]["function"]["name"], "example_greet");

    let second_body = requests[1].json();
    let second_messages = second_body["messages"].as_array().expect("messages");
    let roles: Vec<&str> = second_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["system", "user", "assistant", "tool"]);
    assert_eq!(second_messages[2]["content"], "calling");
    assert_eq!(second_messages[2]["tool_calls"][0]["id"], "call_1");
    assert_eq!(
        second_messages[2]["tool_calls"][0]["function"]["name"],
        "example_greet"
    );
    assert_eq!(
        second_messages[2]["tool_calls"][0]["function"]["arguments"],
        "{\"name\":\"Ada\"}"
    );
    assert_eq!(second_messages[3]["tool_call_id"], "call_1");
    assert_eq!(second_messages[3]["content"], "hello Ada (call 1)");

    let third_body = requests[2].json();
    let third_messages = third_body["messages"].as_array().expect("messages");
    let roles: Vec<&str> = third_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(
        roles,
        vec!["system", "user", "assistant", "tool", "assistant", "user"]
    );
    assert_eq!(third_messages[4]["content"], "first turn done");
    assert_eq!(third_messages[5]["content"], "second question");
}

#[test]
fn denied_malformed_and_unknown_tool_calls_become_error_results_in_order() {
    let mut call_events = tool_call_events(&[
        ("call_ok", "example_greet", "{\"name\":\"Ada\"}"),
        ("call_bad", "example_greet", "{\"name\":5}"),
        ("call_unknown", "missing_tool", "{}"),
        ("call_denied", "example_greet", "{\"name\":\"Bob\"}"),
    ]);
    call_events.push(usage_event(5, 2));
    let mut final_events = text_events("handled", "stop");
    final_events.push(usage_event(9, 4));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(call_events),
        ResponseSpec::sse(final_events),
    ]);
    let (registry, host) = registry_with_plugin("hi");
    let events = event_log();
    let policy_seen = event_log();
    let policy = ScriptedPolicy::new(
        vec![
            ToolDecision::Allow,
            ToolDecision::Allow,
            ToolDecision::Allow,
            ToolDecision::deny("user declined"),
        ],
        Arc::clone(&policy_seen),
    );
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(policy)
        .build()
        .expect("build agent");

    let report = agent.run_turn("use tools").expect("turn");
    assert_eq!(report.outcome.message.content, "handled");
    assert_eq!(report.model_requests, 2);
    assert_eq!(report.tool_rounds, 1);
    assert_eq!(report.tool_calls_handled, 4);
    assert_eq!(host.call_count(), 1);

    let steps = agent.history().turns()[0].steps();
    assert_eq!(steps.len(), 2);
    let results = steps[0].tool_results();
    assert_eq!(results.len(), 4);
    let result_ids: Vec<&str> = results
        .iter()
        .map(|result| result.tool_call_id.as_str())
        .collect();
    assert_eq!(
        result_ids,
        vec!["call_ok", "call_bad", "call_unknown", "call_denied"]
    );
    assert_eq!(results[0].content, "hi Ada (call 1)");
    assert_eq!(results[1].content, "example_greet: name must be a string");
    assert_eq!(results[2].content, "missing_tool: unknown tool");
    assert_eq!(results[3].content, "tool call denied: user declined");

    assert_eq!(
        *policy_seen.lock().expect("policy lock"),
        vec![
            "0:call_ok:example_greet".to_owned(),
            "1:call_bad:example_greet".to_owned(),
            "2:call_unknown:missing_tool".to_owned(),
            "3:call_denied:example_greet".to_owned(),
        ]
    );
    let observed = events.lock().expect("events lock");
    let finishes: Vec<String> = observed
        .iter()
        .filter(|event| event.starts_with("tool-finish:"))
        .cloned()
        .collect();
    assert_eq!(
        finishes,
        vec![
            "tool-finish:0:hi Ada (call 1):false".to_owned(),
            "tool-finish:1:example_greet: name must be a string:true".to_owned(),
            "tool-finish:2:missing_tool: unknown tool:true".to_owned(),
            "tool-finish:3:tool call denied: user declined:true".to_owned(),
        ]
    );
    let starts: Vec<String> = observed
        .iter()
        .filter(|event| event.starts_with("tool-start:"))
        .cloned()
        .collect();
    assert_eq!(
        starts,
        vec![
            "tool-start:0:call_ok:example_greet".to_owned(),
            "tool-start:1:call_bad:example_greet".to_owned(),
            "tool-start:2:call_unknown:missing_tool".to_owned(),
            "tool-start:3:call_denied:example_greet".to_owned(),
        ]
    );

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let body = requests[1].json();
    let messages = body["messages"].as_array().expect("messages");
    let tool_messages: Vec<&Value> = messages
        .iter()
        .filter(|message| message["role"].as_str() == Some("tool"))
        .collect();
    assert_eq!(tool_messages.len(), 4);
    assert_eq!(tool_messages[0]["tool_call_id"], "call_ok");
    assert_eq!(tool_messages[1]["tool_call_id"], "call_bad");
    assert_eq!(tool_messages[2]["tool_call_id"], "call_unknown");
    assert_eq!(tool_messages[3]["tool_call_id"], "call_denied");
    assert_eq!(
        tool_messages[3]["content"],
        "tool call denied: user declined"
    );
    let assistant = messages
        .iter()
        .find(|message| message["role"].as_str() == Some("assistant"))
        .expect("assistant message");
    let call_ids: Vec<&str> = assistant["tool_calls"]
        .as_array()
        .expect("tool calls")
        .iter()
        .map(|call| call["id"].as_str().expect("call id"))
        .collect();
    assert_eq!(
        call_ids,
        vec!["call_ok", "call_bad", "call_unknown", "call_denied"]
    );
}

#[test]
fn context_pruning_applies_before_every_request_across_tool_turns() {
    let old_user = "old context ".repeat(30);
    let old_answer = format!("{} done", "old answer ".repeat(20));
    let new_user = "new question";
    let mut first_events = vec![json!({
        "choices": [{"index": 0, "delta": {"content": "calling old"}}]
    })];
    first_events.extend(tool_call_events(&[(
        "call_old",
        "example_greet",
        "{\"name\":\"Old\"}",
    )]));
    first_events.push(usage_event(4, 1));
    let mut first_final = text_events(&old_answer, "stop");
    first_final.push(usage_event(5, 2));
    let mut second_events = vec![json!({
        "choices": [{"index": 0, "delta": {"content": "calling new"}}]
    })];
    second_events.extend(tool_call_events(&[(
        "call_new",
        "example_greet",
        "{\"name\":\"New\"}",
    )]));
    second_events.push(usage_event(3, 1));
    let mut second_final = text_events("new answer", "stop");
    second_final.push(usage_event(4, 1));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(first_final),
        ResponseSpec::sse(second_events),
        ResponseSpec::sse(second_final),
    ]);
    let (registry, _host) = registry_with_plugin("hello");
    let tools = collect_definitions(&registry);
    let mut turn1_progress = ConversationHistory::new();
    turn1_progress
        .append_user(old_user.clone())
        .expect("user");
    turn1_progress
        .append_assistant(&assistant_message(
            "calling old",
            vec![ToolCall::function(
                "call_old",
                "example_greet",
                "{\"name\":\"Old\"}",
            )],
        ))
        .expect("assistant");
    turn1_progress
        .append_tool_result("call_old", "hello Old (call 1)")
        .expect("result");
    let mut turn1_complete = turn1_progress.clone();
    turn1_complete
        .append_assistant(&assistant_message(&old_answer, Vec::new()))
        .expect("assistant final");
    let mut full1 = turn1_complete.clone();
    full1.append_user(new_user).expect("new user");
    let mut full2 = full1.clone();
    full2
        .append_assistant(&assistant_message(
            "calling new",
            vec![ToolCall::function(
                "call_new",
                "example_greet",
                "{\"name\":\"New\"}",
            )],
        ))
        .expect("new assistant");
    full2
        .append_tool_result("call_new", "hello New (call 2)")
        .expect("new result");
    let mut newest_turn2 = ConversationHistory::new();
    newest_turn2.append_user(new_user).expect("new user");
    newest_turn2
        .append_assistant(&assistant_message(
            "calling new",
            vec![ToolCall::function(
                "call_new",
                "example_greet",
                "{\"name\":\"New\"}",
            )],
        ))
        .expect("new assistant");
    newest_turn2
        .append_tool_result("call_new", "hello New (call 2)")
        .expect("new result");

    let counter = deepseek_exact_prompt_counter().expect("exact prompt counter");
    let need_turn1 = count_history_tokens(&counter, &turn1_progress, &tools);
    let need_turn2 = count_history_tokens(&counter, &newest_turn2, &tools);
    let full1_tokens = count_history_tokens(&counter, &full1, &tools);
    let full2_tokens = count_history_tokens(&counter, &full2, &tools);
    assert!(full2_tokens > full1_tokens);
    assert!(full1_tokens > need_turn1);
    assert!(full1_tokens > need_turn2);
    let lower = need_turn1.max(need_turn2);
    let available = lower + (full1_tokens - lower) / 2;
    assert!(available >= lower);
    assert!(available < full1_tokens);
    let budget = ContextBudget::new(available + 100, 100)
        .with_safety_margin_tokens(0)
        .with_max_tool_output_bytes(1024);

    let events = event_log();
    let policy_seen = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, budget)
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), policy_seen))
        .build()
        .expect("build agent");

    let first_report = agent.run_turn(old_user.clone()).expect("first turn");
    assert_eq!(first_report.outcome.message.content, old_answer);
    assert_eq!(first_report.pruning.omitted_turns, 0);
    let second_report = agent.run_turn(new_user).expect("second turn");
    assert_eq!(second_report.outcome.message.content, "new answer");
    assert_eq!(second_report.model_requests, 2);
    assert_eq!(second_report.tool_rounds, 1);
    assert_eq!(second_report.tool_calls_handled, 1);
    assert_eq!(second_report.pruning.omitted_turns, 1);
    assert!(second_report.pruning.omitted_tokens > 0);

    let observed = events.lock().expect("events lock");
    let pruned_events: Vec<&String> = observed
        .iter()
        .filter(|event| event.starts_with("pruned:1:"))
        .collect();
    assert_eq!(pruned_events.len(), 2);
    assert!(pruned_events
        .iter()
        .all(|event| event.split(':').nth(2).and_then(|value| value.parse::<usize>().ok()).is_some_and(|omitted| omitted > 0)));

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 4);
    let pruned_first_request = requests[2].json();
    let pruned_messages = pruned_first_request["messages"]
        .as_array()
        .expect("messages");
    assert_eq!(pruned_messages.len(), 1);
    assert_eq!(pruned_messages[0]["role"], "user");
    assert_eq!(pruned_messages[0]["content"], "new question");
    let pruned_second_request = requests[3].json();
    let pruned_second_messages = pruned_second_request["messages"]
        .as_array()
        .expect("messages");
    let roles: Vec<&str> = pruned_second_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool"]);
    assert!(!pruned_second_request.to_string().contains("old context"));
    assert!(!pruned_second_request.to_string().contains("old answer"));

    assert_eq!(agent.history().turn_count(), 2);
    assert_eq!(agent.history().turns()[0].user_content(), old_user);
    assert_eq!(agent.history().turns()[1].user_content(), "new question");
}

#[test]
fn pre_cancelled_agent_does_not_call_model_or_change_history() {
    let token = CancellationToken::new();
    token.cancel();
    let config = config_for("http://127.0.0.1:1", "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_cancellation_token(token.clone())
        .build()
        .expect("build agent");
    assert!(agent.is_cancelled());
    assert!(agent.cancellation_token().is_cancelled());
    let error = agent.run_turn("hello").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
}

#[test]
fn cancellation_during_stream_rolls_back_history() {
    let mut events = text_events("partial", "stop");
    events.push(usage_event(1, 1));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(events).with_chunks(8, Duration::from_millis(2))
    ]);
    let token = CancellationToken::new();
    let log = event_log();
    let observer = TestObserver::new(Arc::clone(&log)).cancel_on_text(token.clone());
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(ToolRegistry::new())
        .with_observer(observer)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_cancellation_token(token)
        .build()
        .expect("build agent");
    let error = agent.run_turn("hello").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    assert!(log
        .lock()
        .expect("events lock")
        .iter()
        .any(|event| event == "text:partial"));
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn cancellation_between_tool_calls_stops_before_next_call_and_rolls_back() {
    let mut call_events = tool_call_events(&[
        ("call_1", "example_greet", "{\"name\":\"Ada\"}"),
        ("call_2", "example_greet", "{\"name\":\"Bob\"}"),
    ]);
    call_events.push(usage_event(2, 1));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(call_events)]);
    let (registry, host) = registry_with_plugin("hi");
    let token = CancellationToken::new();
    let events = event_log();
    let observer =
        TestObserver::new(Arc::clone(&events)).cancel_after_tool_finish(token.clone());
    let policy_seen = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(observer)
        .with_policy(ScriptedPolicy::new(Vec::new(), Arc::clone(&policy_seen)))
        .with_cancellation_token(token)
        .build()
        .expect("build agent");
    let error = agent.run_turn("go").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(host.call_count(), 1);
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    assert_eq!(
        *policy_seen.lock().expect("policy lock"),
        vec!["0:call_1:example_greet".to_owned()]
    );
    let observed = events.lock().expect("events lock");
    assert_eq!(
        observed
            .iter()
            .filter(|event| event.starts_with("tool-start:"))
            .cloned()
            .collect::<Vec<String>>(),
        vec!["tool-start:0:call_1:example_greet".to_owned()]
    );
    assert_eq!(
        observed
            .iter()
            .filter(|event| event.starts_with("tool-finish:"))
            .cloned()
            .collect::<Vec<String>>(),
        vec!["tool-finish:0:hi Ada (call 1):false".to_owned()]
    );
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
}

#[test]
fn cancellation_from_policy_decision_prevents_tool_execution() {
    let mut call_events = tool_call_events(&[(
        "call_1",
        "example_greet",
        "{\"name\":\"Ada\"}",
    )]);
    call_events.push(usage_event(2, 1));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(call_events)]);
    let (registry, host) = registry_with_plugin("hi");
    let token = CancellationToken::new();
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(CancellingPolicy {
            token: token.clone(),
            seen: event_log(),
        })
        .with_cancellation_token(token)
        .build()
        .expect("build agent");
    let error = agent.run_turn("go").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(host.call_count(), 0);
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
    let observed = events.lock().expect("events lock");
    assert!(!observed.iter().any(|event| event.starts_with("tool-start:")));
    assert!(!observed.iter().any(|event| event.starts_with("tool-finish:")));
}

#[test]
fn cancellation_from_tool_start_observer_prevents_tool_execution() {
    let mut call_events = tool_call_events(&[(
        "call_1",
        "example_greet",
        "{\"name\":\"Ada\"}",
    )]);
    call_events.push(usage_event(2, 1));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(call_events)]);
    let (registry, host) = registry_with_plugin("hi");
    let token = CancellationToken::new();
    let events = event_log();
    let observer =
        TestObserver::new(Arc::clone(&events)).cancel_on_tool_start(token.clone());
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(observer)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_cancellation_token(token)
        .build()
        .expect("build agent");
    let error = agent.run_turn("go").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(host.call_count(), 0);
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
    let observed = events.lock().expect("events lock");
    assert!(observed
        .iter()
        .any(|event| event == "tool-start:0:call_1:example_greet"));
    assert!(!observed.iter().any(|event| event.starts_with("tool-finish:")));
}

#[test]
fn max_tool_rounds_guard_errors_and_rolls_back_history() {
    let replies: Vec<ResponseSpec> = (0..3)
        .map(|index| {
            let call_id = format!("call_{}", index + 1);
            let mut events =
                tool_call_events(&[(call_id.as_str(), "example_greet", "{\"name\":\"Ada\"}")]);
            events.push(usage_event(1, 1));
            ResponseSpec::sse(events)
        })
        .collect();
    let (base, captured) = spawn_server(replies);
    let (registry, host) = registry_with_plugin("hi");
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_max_tool_rounds(2)
        .build()
        .expect("build agent");
    let error = agent.run_turn("loop").expect_err("guard");
    match error {
        AgentError::Protocol { message } => {
            assert!(message.contains("maximum tool rounds"));
            assert!(message.contains("2"));
        }
        other => panic!("expected protocol error, got {other:?}"),
    }
    assert_eq!(host.call_count(), 2);
    assert_eq!(captured.lock().expect("captured lock").len(), 3);
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    let observed = events.lock().expect("events lock");
    assert_eq!(
        observed
            .iter()
            .filter(|event| event.as_str() == "turn-finished:tool_calls")
            .count(),
        2
    );
}

#[test]
fn http_failure_does_not_corrupt_history_and_agent_recovers() {
    let (base, captured) = spawn_server(vec![
        ResponseSpec::status("500 Internal Server Error", "{\"error\":\"boom\"}"),
        ResponseSpec::sse({
            let mut events = text_events("recovered", "stop");
            events.push(usage_event(2, 3));
            events
        }),
    ]);
    let (registry, _host) = registry_with_plugin("hi");
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("build agent");
    let error = agent.run_turn("fails").expect_err("http error");
    match error {
        AgentError::Http { status, class, .. } => {
            assert_eq!(status, 500);
            assert_eq!(class, HttpStatusClass::ServerError);
        }
        other => panic!("expected http error, got {other:?}"),
    }
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    let report = agent.run_turn("works").expect("recovered turn");
    assert_eq!(report.outcome.message.content, "recovered");
    assert_eq!(agent.history().turn_count(), 1);
    assert_eq!(agent.history().turns()[0].user_content(), "works");
    assert_eq!(agent.completed_turns(), 1);
    assert_eq!(captured.lock().expect("captured lock").len(), 2);
}

#[test]
fn malformed_stream_error_does_not_corrupt_history_and_agent_recovers() {
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse_raw(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"}}]}\n\n",
        ),
        ResponseSpec::sse({
            let mut events = text_events("ok", "stop");
            events.push(usage_event(1, 1));
            events
        }),
    ]);
    let (registry, _host) = registry_with_plugin("hi");
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("build agent");
    let error = agent.run_turn("first").expect_err("protocol");
    assert!(matches!(error, AgentError::Protocol { .. }));
    assert_eq!(agent.history().turn_count(), 0);
    let report = agent.run_turn("second").expect("recovered turn");
    assert_eq!(report.outcome.message.content, "ok");
    assert_eq!(agent.history().turn_count(), 1);
    assert_eq!(agent.history().turns()[0].user_content(), "second");
    assert_eq!(captured.lock().expect("captured lock").len(), 2);
}

#[test]
fn context_overflow_errors_without_appending_turn() {
    let budget = ContextBudget::new(5, 1)
        .with_safety_margin_tokens(0)
        .with_max_tool_output_bytes(1024);
    let config = config_for("http://127.0.0.1:1", "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, budget)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("build agent");
    let error = agent
        .run_turn("this message is far too long for the configured budget")
        .expect_err("context overflow");
    match error {
        AgentError::Context { message } => {
            assert!(message.contains("prompt tokens"));
        }
        other => panic!("expected context error, got {other:?}"),
    }
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
}

#[test]
fn unknown_model_uses_conservative_prompt_counter() {
    let (base, captured) = spawn_server(vec![ResponseSpec::sse({
        let mut events = text_events("hello back", "stop");
        events.push(usage_event(3, 2));
        events
    })]);
    let (registry, _host) = registry_with_plugin("hi");
    let config = config_for(&base, "mystery-model", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("build agent");
    let report = agent.run_turn("hi").expect("turn");
    assert_eq!(report.outcome.message.content, "hello back");
    assert_eq!(report.model_requests, 1);
    assert_eq!(report.pruning, ContextPruning::default());
    assert_eq!(agent.history().turn_count(), 1);
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let body = requests[0].json();
    assert_eq!(body["model"], "mystery-model");
    assert_eq!(body["tools"].as_array().expect("tools").len(), 1);
}

#[test]
fn custom_token_counter_override_controls_prompt_accounting() {
    let config = config_for("http://127.0.0.1:1", "mystery-model", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_token_counter(Arc::new(HugeCounter))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("build agent");
    let error = agent.run_turn("hi").expect_err("huge count overflows");
    match error {
        AgentError::Context { message } => {
            assert!(message.contains("prompt tokens"));
        }
        other => panic!("expected context error, got {other:?}"),
    }
    assert_eq!(agent.history().turn_count(), 0);
}

#[test]
fn agent_builder_requires_policy_and_validates_configuration() {
    let config = config_for("http://127.0.0.1:1", "deepseek-v4.1-flash", "");
    let error = Agent::builder(config.clone(), generous_budget())
        .build()
        .err()
        .expect("missing policy");
    match error {
        AgentError::Config { message } => assert!(message.contains("tool policy")),
        other => panic!("expected config error, got {other:?}"),
    }
    let error = Agent::builder(config.clone(), generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_max_tool_rounds(0)
        .build()
        .err()
        .expect("zero rounds");
    match error {
        AgentError::Config { message } => assert!(message.contains("max_tool_rounds")),
        other => panic!("expected config error, got {other:?}"),
    }
    let error = Agent::builder(config.clone(), generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_session_header("Authorization", "Bearer duplicate")
        .build()
        .err()
        .expect("duplicate header");
    assert!(matches!(error, AgentError::Config { .. }));
    let error = Agent::builder(config, ContextBudget::new(10, 10))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .build()
        .err()
        .expect("invalid budget");
    assert!(matches!(error, AgentError::Context { .. }));
}

struct LateResultTool {
    token: CancellationToken,
    observed: Arc<Mutex<Vec<String>>>,
}

impl Tool for LateResultTool {
    fn name(&self) -> &str {
        "cancel_late"
    }

    fn description(&self) -> &str {
        "cancels while executing and returns a late result"
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }

    fn execute(&self, _arguments: &Value) -> ToolResult {
        ToolResult::error("execute fallback should not be used")
    }

    fn execute_cancellable(
        &self,
        _arguments: &Value,
        cancellation: &CancellationToken,
    ) -> ToolResult {
        let mut observed = self.observed.lock().expect("observed lock");
        observed.push(format!("entry:{}", cancellation.is_cancelled()));
        self.token.cancel();
        observed.push(format!("after-cancel:{}", cancellation.is_cancelled()));
        ToolResult::success("late result")
    }
}

struct PanickingCancellableTool;

impl Tool for PanickingCancellableTool {
    fn name(&self) -> &str {
        "panic_cancellable"
    }

    fn description(&self) -> &str {
        "panics through the cancellable hook"
    }

    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }

    fn execute(&self, _arguments: &Value) -> ToolResult {
        ToolResult::success("execute fallback should not be used")
    }

    fn execute_cancellable(
        &self,
        _arguments: &Value,
        _cancellation: &CancellationToken,
    ) -> ToolResult {
        panic!("cancellable boom");
    }
}

#[test]
fn sequential_tool_cancellation_observes_token_and_suppresses_late_result() {
    let mut call_events = tool_call_events(&[("call_1", "cancel_late", "{}")]);
    call_events.push(usage_event(2, 1));
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(call_events)]);
    let token = CancellationToken::new();
    let observed = Arc::new(Mutex::new(Vec::new()));
    let mut registry = ToolRegistry::new();
    registry
        .register(LateResultTool {
            token: token.clone(),
            observed: Arc::clone(&observed),
        })
        .expect("register late tool");
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_cancellation_token(token)
        .build()
        .expect("build agent");

    let error = agent.run_turn("go").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(
        *observed.lock().expect("observed lock"),
        vec!["entry:false".to_owned(), "after-cancel:true".to_owned()]
    );
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
    let observed_events = events.lock().expect("events lock");
    assert!(observed_events
        .iter()
        .any(|event| event == "tool-start:0:call_1:cancel_late"));
    assert!(!observed_events.iter().any(|event| event.starts_with("tool-finish:")));
}

#[test]
fn cancellable_tool_panics_become_error_results() {
    let mut call_events = tool_call_events(&[("call_boom", "panic_cancellable", "{}")]);
    call_events.push(usage_event(1, 1));
    let mut final_events = text_events("done", "stop");
    final_events.push(usage_event(2, 1));
    let (base, _captured) = spawn_server(vec![
        ResponseSpec::sse(call_events),
        ResponseSpec::sse(final_events),
    ]);
    let mut registry = ToolRegistry::new();
    registry
        .register(PanickingCancellableTool)
        .expect("register panicking tool");
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_cancellation_token(CancellationToken::new())
        .build()
        .expect("build agent");

    let report = agent.run_turn("panic").expect("turn survives panic");
    assert_eq!(report.outcome.message.content, "done");
    assert_eq!(report.tool_calls_handled, 1);
    let results = agent.history().turns()[0].steps()[0].tool_results();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].tool_call_id, "call_boom");
    assert_eq!(results[0].content, "panic_cancellable: tool execution panicked");
}

#[test]
fn malformed_tool_arguments_become_error_results_for_both_prompt_renderers() {
    for model in ["deepseek-v4.1-flash", "minicpm5-2b"] {
        let first = tool_call_events(&[("call_bad", "example_greet", "{not json")]);
        let second = text_events("recovered", "stop");
        let (base, captured) = spawn_server(vec![
            ResponseSpec::sse(first),
            ResponseSpec::sse(second),
        ]);
        let config = config_for(&base, model, "You are helpful.");
        let (registry, host) = registry_with_plugin("hello");
        let events = event_log();
        let mut agent = Agent::builder(config, generous_budget())
            .with_registry(registry)
            .with_observer(TestObserver::new(Arc::clone(&events)))
            .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
            .build()
            .expect("build agent");

        let report = agent
            .run_turn("bad tool arguments")
            .expect("turn continues after malformed tool arguments");
        assert_eq!(report.outcome.message.content, "recovered", "model {model}");
        assert_eq!(report.model_requests, 2, "model {model}");
        assert_eq!(report.tool_rounds, 1, "model {model}");
        assert_eq!(report.tool_calls_handled, 1, "model {model}");
        assert_eq!(host.call_count(), 0, "model {model}");
        let results = agent.history().turns()[0].steps()[0].tool_results();
        assert_eq!(results.len(), 1, "model {model}");
        assert!(
            results[0].content.contains("invalid JSON arguments"),
            "model {model}: {}",
            results[0].content
        );
        let stored_call = &agent.history().turns()[0].steps()[0].assistant().tool_calls[0];
        assert_eq!(stored_call.function.arguments, "{}", "model {model}");

        let requests = captured.lock().expect("captured lock");
        assert_eq!(requests.len(), 2, "model {model}");
        let second_messages = requests[1].json()["messages"]
            .as_array()
            .expect("messages")
            .clone();
        let assistant_call = second_messages
            .iter()
            .find(|message| message["role"] == "assistant" && message.get("tool_calls").is_some())
            .expect("assistant tool call in second request");
        assert_eq!(
            assistant_call["tool_calls"][0]["function"]["arguments"],
            "{}",
            "model {model}"
        );
        let tool_message = second_messages
            .iter()
            .find(|message| message["role"] == "tool")
            .expect("tool result in second request");
        assert!(
            tool_message["content"]
                .as_str()
                .expect("tool content")
                .contains("invalid JSON arguments"),
            "model {model}"
        );
    }
}

#[test]
fn nested_object_tool_arguments_are_preserved_for_both_prompt_renderers() {
    let nested = "{\"name\":\"Ada\",\"state\":{\"on\":{\"on\":true}}}";
    for model in ["deepseek-v4.1-flash", "minicpm5-2b"] {
        let first = tool_call_events(&[("call_state", "example_greet", nested)]);
        let second = text_events("done", "stop");
        let (base, captured) = spawn_server(vec![
            ResponseSpec::sse(first),
            ResponseSpec::sse(second),
        ]);
        let config = config_for(&base, model, "You are helpful.");
        let (registry, host) = registry_with_plugin("hello");
        let mut agent = Agent::builder(config, generous_budget())
            .with_registry(registry)
            .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
            .build()
            .expect("build agent");

        let report = agent
            .run_turn("nested tool arguments")
            .expect("turn continues with nested tool arguments");
        assert_eq!(report.outcome.message.content, "done", "model {model}");
        assert_eq!(report.model_requests, 2, "model {model}");
        assert_eq!(report.tool_calls_handled, 1, "model {model}");
        assert_eq!(host.call_count(), 1, "model {model}");
        let stored_call = &agent.history().turns()[0].steps()[0].assistant().tool_calls[0];
        assert_eq!(stored_call.function.arguments, nested, "model {model}");

        let requests = captured.lock().expect("captured lock");
        assert_eq!(requests.len(), 2, "model {model}");
        let second_messages = requests[1].json()["messages"]
            .as_array()
            .expect("messages")
            .clone();
        let assistant_call = second_messages
            .iter()
            .find(|message| message["role"] == "assistant" && message.get("tool_calls").is_some())
            .expect("assistant tool call in second request");
        assert_eq!(
            assistant_call["tool_calls"][0]["function"]["arguments"],
            nested,
            "model {model}"
        );
    }
}

fn notification_event(id: &str, text: &str) -> SyntheticEvent {
    SyntheticEvent::new(
        id,
        "scheduler",
        "job_completed",
        text,
        json!({"completed_at": "2026-12-29T06:58:54Z", "job_id": "job-1"}),
    )
    .expect("notification event")
}

fn step_notification(id: &str, text: &str) -> StepNotification {
    StepNotification::new(notification_event(id, text), id)
}

enum SourceReply {
    Batch(Vec<StepNotification>),
    Error(String),
}

struct FakeNotificationSourceState {
    replies: VecDeque<SourceReply>,
    acked: Vec<String>,
    ack_error: Option<String>,
    ack_errors: Vec<(String, String)>,
    poll_calls: usize,
}

#[derive(Clone)]
struct FakeNotificationSource {
    state: Arc<Mutex<FakeNotificationSourceState>>,
}

impl FakeNotificationSource {
    fn new(replies: Vec<SourceReply>) -> Self {
        Self {
            state: Arc::new(Mutex::new(FakeNotificationSourceState {
                replies: replies.into(),
                acked: Vec::new(),
                ack_error: None,
                ack_errors: Vec::new(),
                poll_calls: 0,
            })),
        }
    }

    fn with_ack_error(self, message: &str) -> Self {
        self.state
            .lock()
            .expect("source lock")
            .ack_error = Some(message.to_owned());
        self
    }

    fn with_ack_error_for(self, ack_id: &str, message: &str) -> Self {
        self.state
            .lock()
            .expect("source lock")
            .ack_errors
            .push((ack_id.to_owned(), message.to_owned()));
        self
    }

    fn acked(&self) -> Vec<String> {
        self.state.lock().expect("source lock").acked.clone()
    }

    fn poll_calls(&self) -> usize {
        self.state.lock().expect("source lock").poll_calls
    }
}

impl StepNotificationSource for FakeNotificationSource {
    fn poll_notifications(&mut self) -> Result<Vec<StepNotification>, String> {
        let mut state = self.state.lock().expect("source lock");
        state.poll_calls += 1;
        match state
            .replies
            .pop_front()
            .unwrap_or(SourceReply::Batch(Vec::new()))
        {
            SourceReply::Batch(batch) => Ok(batch),
            SourceReply::Error(message) => Err(message),
        }
    }

    fn acknowledge_notification(&mut self, ack_id: &str) -> Result<(), String> {
        let mut state = self.state.lock().expect("source lock");
        if let Some(position) = state
            .ack_errors
            .iter()
            .position(|(id, _)| id == ack_id)
        {
            return Err(state.ack_errors.remove(position).1);
        }
        if let Some(message) = state.ack_error.take() {
            return Err(message);
        }
        state.acked.push(ack_id.to_owned());
        Ok(())
    }
}

fn message_contents(messages: &[ChatMessage]) -> Vec<String> {
    messages
        .iter()
        .map(|message| match message {
            ChatMessage::User { content } => format!("user:{content}"),
            ChatMessage::SyntheticEvent { event } => {
                format!("notification:{}:{}", event.id(), event.text())
            }
            ChatMessage::Assistant { content, .. } => {
                format!("assistant:{}", content.as_deref().unwrap_or(""))
            }
            ChatMessage::Tool { tool_call_id, .. } => format!("tool:{tool_call_id}"),
            ChatMessage::System { content } => format!("system:{content}"),
        })
        .collect()
}

#[test]
fn step_boundary_batch_injects_notifications_in_one_request_oldest_first_and_acks_on_success() {
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("handled", "stop"))]);
    let source = FakeNotificationSource::new(vec![SourceReply::Batch(vec![
        step_notification("evt-1", "first job done"),
        step_notification("evt-2", "second job done"),
        step_notification("evt-3", "third job done"),
    ])]);
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let report = agent.run_turn("work").expect("turn");

    assert_eq!(report.outcome.message.content, "handled");
    assert_eq!(report.model_requests, 1);
    assert_eq!(source.poll_calls(), 1);
    assert_eq!(source.acked(), vec!["evt-1", "evt-2", "evt-3"]);
    let turn = &agent.history().turns()[0];
    assert_eq!(
        message_contents(&turn.messages()),
        vec![
            "user:work".to_owned(),
            "notification:evt-1:first job done".to_owned(),
            "notification:evt-2:second job done".to_owned(),
            "notification:evt-3:third job done".to_owned(),
            "assistant:handled".to_owned(),
        ]
    );
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 1);
    let messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"], "work");
    for (index, id) in ["evt-1", "evt-2", "evt-3"].iter().enumerate() {
        let message = &messages[index + 1];
        assert_eq!(message["role"], "user");
        let content = message["content"].as_str().expect("content");
        assert!(content.contains(&format!("id=\"{id}\"")), "{content}");
    }
    let observed = events.lock().expect("events lock");
    let notifications: Vec<String> = observed
        .iter()
        .filter(|event| event.starts_with("notification:"))
        .cloned()
        .collect();
    assert_eq!(
        notifications,
        vec![
            "notification:evt-1:first job done".to_owned(),
            "notification:evt-2:second job done".to_owned(),
            "notification:evt-3:third job done".to_owned(),
        ]
    );
}

#[test]
fn notification_only_turn_promotes_batch_oldest_first_and_acks_on_success() {
    let (base, captured) =
        spawn_server(vec![ResponseSpec::sse(text_events("notifications handled", "stop"))]);
    let source = FakeNotificationSource::new(vec![SourceReply::Batch(vec![
        step_notification("evt-1", "first job done"),
        step_notification("evt-2", "second job done"),
    ])]);
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let report = agent.run_notification_turn().expect("notification turn");

    assert_eq!(report.outcome.message.content, "notifications handled");
    assert_eq!(report.model_requests, 1);
    assert_eq!(source.acked(), vec!["evt-1", "evt-2"]);
    assert_eq!(
        message_contents(&agent.history().messages()),
        vec![
            "notification:evt-1:first job done".to_owned(),
            "notification:evt-2:second job done".to_owned(),
            "assistant:notifications handled".to_owned(),
        ]
    );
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
    let observed = events.lock().expect("events lock");
    let notifications: Vec<String> = observed
        .iter()
        .filter(|event| event.starts_with("notification:"))
        .cloned()
        .collect();
    assert_eq!(
        notifications,
        vec![
            "notification:evt-1:first job done".to_owned(),
            "notification:evt-2:second job done".to_owned(),
        ]
    );
}

#[test]
fn notification_only_turn_without_pending_notifications_fails_without_a_request() {
    let (base, captured) = spawn_server(Vec::new());
    let source = FakeNotificationSource::new(vec![SourceReply::Batch(Vec::new())]);
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let error = agent
        .run_notification_turn()
        .expect_err("empty notification turn");

    match error {
        AgentError::ExternalMessage { message } => {
            assert!(message.contains("without pending notifications"), "{message}");
        }
        other => panic!("expected external message error, got {other:?}"),
    }
    assert!(source.acked().is_empty());
    assert_eq!(agent.history().turn_count(), 0);
    assert!(captured.lock().expect("captured lock").is_empty());
}

#[test]
fn duplicate_notifications_in_one_batch_are_injected_and_acknowledged_once() {
    let (base, captured) = spawn_server(vec![ResponseSpec::sse(text_events("ok", "stop"))]);
    let source = FakeNotificationSource::new(vec![SourceReply::Batch(vec![
        step_notification("evt-1", "duplicate"),
        step_notification("evt-1", "duplicate"),
    ])]);
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    agent.run_turn("work").expect("turn");

    assert_eq!(source.acked(), vec!["evt-1"]);
    assert_eq!(
        message_contents(&agent.history().turns()[0].messages()),
        vec![
            "user:work".to_owned(),
            "notification:evt-1:duplicate".to_owned(),
            "assistant:ok".to_owned(),
        ]
    );
    let requests = captured.lock().expect("captured lock");
    let body = requests[0].json()["messages"].to_string();
    assert_eq!(body.matches("evt-1").count(), 1, "{body}");
}

#[test]
fn mid_turn_notifications_inject_after_tool_step_and_share_the_next_model_step() {
    let mut call_events = tool_call_events(&[(
        "call_1",
        "example_greet",
        "{\"name\":\"Ada\"}",
    )]);
    call_events.push(usage_event(4, 2));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(call_events),
        ResponseSpec::sse(text_events("done", "stop")),
    ]);
    let (registry, _host) = registry_with_plugin("hi");
    let source = FakeNotificationSource::new(vec![
        SourceReply::Batch(Vec::new()),
        SourceReply::Batch(vec![
            step_notification("evt-1", "mid first"),
            step_notification("evt-2", "mid second"),
        ]),
    ]);
    let events = event_log();
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(TestObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let report = agent.run_turn("start").expect("turn");

    assert_eq!(report.model_requests, 2);
    assert_eq!(report.tool_rounds, 1);
    assert_eq!(source.acked(), vec!["evt-1", "evt-2"]);
    assert_eq!(
        message_contents(&agent.history().turns()[0].messages()),
        vec![
            "user:start".to_owned(),
            "assistant:".to_owned(),
            "tool:call_1".to_owned(),
            "notification:evt-1:mid first".to_owned(),
            "notification:evt-2:mid second".to_owned(),
            "assistant:done".to_owned(),
        ]
    );
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let first_messages = requests[0].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    assert_eq!(first_messages.len(), 1);
    assert_eq!(first_messages[0]["content"], "start");
    let second_messages = requests[1].json()["messages"]
        .as_array()
        .expect("messages")
        .clone();
    let roles: Vec<&str> = second_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(roles, vec!["user", "assistant", "tool", "user", "user"]);
    let third = second_messages[3]["content"].as_str().expect("content");
    let fourth = second_messages[4]["content"].as_str().expect("content");
    assert!(third.contains("id=\"evt-1\""), "{third}");
    assert!(fourth.contains("id=\"evt-2\""), "{fourth}");
    let observed = events.lock().expect("events lock");
    let tool_finish = observed
        .iter()
        .position(|event| event.starts_with("tool-finish:"))
        .expect("tool finish");
    let first_notification = observed
        .iter()
        .position(|event| event == "notification:evt-1:mid first")
        .expect("first notification");
    let second_notification = observed
        .iter()
        .position(|event| event == "notification:evt-2:mid second")
        .expect("second notification");
    let second_pruned = observed
        .iter()
        .enumerate()
        .filter(|(_, event)| event.starts_with("pruned:"))
        .nth(1)
        .map(|(index, _)| index)
        .expect("second context projection");
    assert!(tool_finish < first_notification);
    assert!(first_notification < second_notification);
    assert!(second_notification < second_pruned);
}

#[test]
fn failed_step_retains_injected_notifications_without_reinjection_and_acknowledges_later() {
    let (base, captured) = spawn_server(vec![
        ResponseSpec::status("500 Internal Server Error", "{\"error\":\"boom\"}"),
        ResponseSpec::sse(text_events("recovered", "stop")),
    ]);
    let source = FakeNotificationSource::new(vec![
        SourceReply::Batch(vec![
            step_notification("evt-1", "first job done"),
            step_notification("evt-2", "second job done"),
        ]),
        SourceReply::Batch(vec![
            step_notification("evt-1", "first job done"),
            step_notification("evt-2", "second job done"),
        ]),
    ]);
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let error = agent.run_turn("fails").expect_err("http error");
    assert!(matches!(error, AgentError::Http { status: 500, .. }));
    assert!(source.acked().is_empty());
    assert_eq!(
        message_contents(&agent.history().messages()),
        vec![
            "notification:evt-1:first job done".to_owned(),
            "notification:evt-2:second job done".to_owned(),
        ]
    );

    let report = agent.run_turn("try again").expect("recovered turn");
    assert_eq!(report.outcome.message.content, "recovered");
    assert_eq!(source.poll_calls(), 2);
    assert_eq!(source.acked(), vec!["evt-1", "evt-2"]);
    assert_eq!(
        message_contents(&agent.history().messages()),
        vec![
            "notification:evt-1:first job done".to_owned(),
            "notification:evt-2:second job done".to_owned(),
            "user:try again".to_owned(),
            "assistant:recovered".to_owned(),
        ]
    );
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_body = requests[1].json()["messages"].to_string();
    assert_eq!(second_body.matches("evt-1").count(), 1, "{second_body}");
    assert_eq!(second_body.matches("evt-2").count(), 1, "{second_body}");
}

#[test]
fn failed_later_step_after_mid_turn_injection_retains_messages_and_acks_after_success() {
    let mut call_events = tool_call_events(&[(
        "call_1",
        "example_greet",
        "{\"name\":\"Ada\"}",
    )]);
    call_events.push(usage_event(1, 1));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(call_events),
        ResponseSpec::status("500 Internal Server Error", "{\"error\":\"boom\"}"),
        ResponseSpec::sse(text_events("next done", "stop")),
    ]);
    let (registry, _host) = registry_with_plugin("hi");
    let source = FakeNotificationSource::new(vec![
        SourceReply::Batch(Vec::new()),
        SourceReply::Batch(vec![step_notification("evt-1", "mid turn")]),
        SourceReply::Batch(Vec::new()),
    ]);
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let error = agent.run_turn("run").expect_err("second step fails");
    assert!(matches!(error, AgentError::Http { status: 500, .. }));
    assert!(source.acked().is_empty());
    assert_eq!(
        message_contents(&agent.history().messages()),
        vec!["notification:evt-1:mid turn".to_owned()]
    );

    let report = agent.run_turn("next").expect("recovered turn");
    assert_eq!(report.outcome.message.content, "next done");
    assert_eq!(source.acked(), vec!["evt-1"]);
    assert_eq!(
        message_contents(&agent.history().messages()),
        vec![
            "notification:evt-1:mid turn".to_owned(),
            "user:next".to_owned(),
            "assistant:next done".to_owned(),
        ]
    );
    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    let third_body = requests[2].json()["messages"].to_string();
    assert_eq!(third_body.matches("evt-1").count(), 1, "{third_body}");
}

#[test]
fn provider_error_at_step_boundary_fails_turn_without_injecting_or_acking() {
    let (base, captured) = spawn_server(Vec::new());
    let source =
        FakeNotificationSource::new(vec![SourceReply::Error("provider failed".to_owned())]);
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let error = agent.run_turn("hi").expect_err("provider error");
    match error {
        AgentError::ExternalMessage { message } => {
            assert_eq!(message, "provider failed");
        }
        other => panic!("expected external message error, got {other:?}"),
    }
    assert!(source.acked().is_empty());
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    assert!(captured.lock().expect("captured lock").is_empty());
}

#[test]
fn partial_ack_failure_keeps_failed_ids_for_next_ack_and_attempts_remaining_batch_ids() {
    let (base, _captured) = spawn_server(vec![
        ResponseSpec::sse(text_events("first reply", "stop")),
        ResponseSpec::sse(text_events("second reply", "stop")),
    ]);
    let source = FakeNotificationSource::new(vec![SourceReply::Batch(vec![
        step_notification("evt-1", "first"),
        step_notification("evt-2", "second"),
        step_notification("evt-3", "third"),
    ])])
    .with_ack_error_for("evt-2", "second ack failed");
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let error = agent.run_turn("first").expect_err("partial ack error");
    match error {
        AgentError::Acknowledge { message } => assert_eq!(message, "second ack failed"),
        other => panic!("expected acknowledge error, got {other:?}"),
    }
    assert_eq!(source.acked(), vec!["evt-1", "evt-3"]);

    let report = agent.run_turn("second").expect("second turn");
    assert_eq!(report.outcome.message.content, "second reply");
    assert_eq!(source.acked(), vec!["evt-1", "evt-3", "evt-2"]);
}

#[test]
fn acknowledgement_error_surfaces_and_retries_on_next_successful_step() {
    let (base, _captured) = spawn_server(vec![
        ResponseSpec::sse(text_events("first reply", "stop")),
        ResponseSpec::sse(text_events("second reply", "stop")),
    ]);
    let source = FakeNotificationSource::new(vec![SourceReply::Batch(vec![
        step_notification("evt-1", "ack me"),
    ])])
    .with_ack_error("ack failed");
    let config = config_for(&base, "deepseek-v4.1-flash", "");
    let mut agent = Agent::builder(config, generous_budget())
        .with_policy(ScriptedPolicy::new(Vec::new(), event_log()))
        .with_step_notifications(source.clone())
        .build()
        .expect("build agent");

    let error = agent.run_turn("first").expect_err("ack error");
    match error {
        AgentError::Acknowledge { message } => assert_eq!(message, "ack failed"),
        other => panic!("expected acknowledge error, got {other:?}"),
    }
    assert!(source.acked().is_empty());
    assert_eq!(
        message_contents(&agent.history().messages()),
        vec!["notification:evt-1:ack me".to_owned()]
    );

    let report = agent.run_turn("second").expect("second turn");
    assert_eq!(report.outcome.message.content, "second reply");
    assert_eq!(source.acked(), vec!["evt-1"]);
}
