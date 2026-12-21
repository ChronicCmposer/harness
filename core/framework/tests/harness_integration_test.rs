use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use example_plugin::ExamplePlugin;
use framework::{
    Agent, AgentConfig, AssistantMessage, ChatMessage, ContextBudget, ContextPruning,
    ConversationHistory, DeepSeekRenderer, EndpointConfig, MiniCpmRenderer, ModelFamily,
    ModelOptions, Observer, PendingToolCall, PromptError, PromptInput, PromptRenderer,
    PromptTokenCounter, TOOL_OUTPUT_ELISION_MARKER, TemplateOptions, ToolCall, ToolDecision,
    ToolDefinition, ToolPolicy, ToolRegistry, ToolResult, TurnMetadata, cap_tool_output,
    deepseek_exact_prompt_counter, deepseek_tokenizer, exact_prompt_counter_for_model,
    infer_model_family, minicpm_tokenizer, normalize_model_name, prompt_renderer_for_model,
    token_counter_for_model, verify_deepseek_template, verify_minicpm_template,
};
use serde_json::{Value, json};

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
            chunk_size: 19,
            delay: Duration::ZERO,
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

fn event_log() -> Arc<Mutex<Vec<String>>> {
    Arc::new(Mutex::new(Vec::new()))
}

struct RecordingObserver {
    events: Arc<Mutex<Vec<String>>>,
}

impl RecordingObserver {
    fn new(events: Arc<Mutex<Vec<String>>>) -> Self {
        Self { events }
    }

    fn push(&self, event: String) {
        self.events.lock().expect("events lock").push(event);
    }
}

impl Observer for RecordingObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.push(format!("text:{delta}"));
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.push(format!("reasoning:{delta}"));
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        self.push(format!("tool-start:{}:{}:{}", call.index, call.id, call.name));
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        self.push(format!(
            "tool-finish:{}:{}:{}",
            call.index, result.content, result.is_error
        ));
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
        self.seen
            .lock()
            .expect("policy lock")
            .push(format!("{}:{}:{}", call.index, call.id, call.name));
        self.decisions.pop_front().unwrap_or(ToolDecision::Allow)
    }
}

fn assistant_message(content: &str, tool_calls: Vec<ToolCall>) -> AssistantMessage {
    AssistantMessage {
        content: content.to_owned(),
        reasoning_content: None,
        tool_calls,
    }
}

fn collect_definitions(registry: &ToolRegistry) -> Vec<ToolDefinition> {
    registry
        .names()
        .into_iter()
        .filter_map(|name| registry.get(name))
        .map(|tool| ToolDefinition::new(tool.name(), tool.description(), tool.parameters()))
        .collect()
}

fn count_history_tokens(
    counter: &dyn PromptTokenCounter,
    system_prompt: &str,
    history: &ConversationHistory,
    tools: &[ToolDefinition],
) -> usize {
    let input = PromptInput {
        system_prompt: Some(system_prompt.to_owned()),
        messages: history.messages(),
        tools: tools.to_vec(),
        template: TemplateOptions::default(),
    };
    counter.count_prompt_tokens(&input).expect("prompt tokens")
}

#[test]
fn thin_harness_tool_turn_pruning_caps_and_exact_accounting() {
    let cap = 64usize;
    let prefix = "long-prefix-".repeat(10);
    let allowed_raw = format!("{prefix} Ada (call 1)");
    let stored_allowed = cap_tool_output(&allowed_raw, cap);
    let stored_denied = cap_tool_output("tool call denied: blocked by policy", cap);
    assert!(stored_allowed.contains(TOOL_OUTPUT_ELISION_MARKER));
    assert!(stored_allowed.len() <= cap);
    assert_eq!(stored_denied, "tool call denied: blocked by policy");

    let calls = [
        ("call_1", "example_greet", "{\"name\":\"Ada\"}"),
        ("call_2", "example_greet", "{\"name\":\"Bob\"}"),
    ];
    let mut first_events = vec![json!({
        "id": "resp-1",
        "model": "deepseek-v4.1-flash",
        "choices": [{"index": 0, "delta": {"content": "calling tools"}}]
    })];
    first_events.extend(tool_call_events(&calls));
    first_events.push(usage_event(11, 4));
    let mut second_events = vec![
        json!({
            "id": "resp-2",
            "model": "deepseek-v4.1-flash",
            "choices": [{"index": 0, "delta": {"content": "first turn answer"}}]
        }),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
    ];
    second_events.push(usage_event(22, 6));
    let mut third_events = text_events("second turn answer", "stop");
    third_events.push(usage_event(33, 8));
    let (base, captured) = spawn_server(vec![
        ResponseSpec::sse(first_events),
        ResponseSpec::sse(second_events),
        ResponseSpec::sse(third_events),
    ]);

    let plugin = ExamplePlugin::new(prefix.clone());
    let host = plugin.host();
    let mut registry = ToolRegistry::new();
    plugin.install(&mut registry).expect("install plugin");
    let tools = collect_definitions(&registry);

    let system_prompt = "You are a thin harness.";
    let counter = deepseek_exact_prompt_counter().expect("exact prompt counter");
    let tool_call_1 = ToolCall::function("call_1", "example_greet", "{\"name\":\"Ada\"}");
    let tool_call_2 = ToolCall::function("call_2", "example_greet", "{\"name\":\"Bob\"}");

    let mut turn1_progress =
        ConversationHistory::with_max_tool_output_bytes(cap).expect("history cap");
    turn1_progress
        .append_user("first question")
        .expect("append user");
    turn1_progress
        .append_assistant(&assistant_message(
            "calling tools",
            vec![tool_call_1.clone(), tool_call_2.clone()],
        ))
        .expect("append assistant");
    let returned_allowed = turn1_progress
        .append_tool_result("call_1", allowed_raw.clone())
        .expect("append allowed result");
    assert_eq!(returned_allowed, stored_allowed);
    turn1_progress
        .append_tool_result("call_2", "tool call denied: blocked by policy")
        .expect("append denied result");
    let mut turn1_complete = turn1_progress.clone();
    turn1_complete
        .append_assistant(&assistant_message("first turn answer", Vec::new()))
        .expect("append final assistant");
    let mut full_turn2 = turn1_complete.clone();
    full_turn2
        .append_user("second question")
        .expect("append second user");
    let mut newest_turn2 = ConversationHistory::new();
    newest_turn2
        .append_user("second question")
        .expect("append newest user");

    let turn1_tokens = count_history_tokens(&counter, system_prompt, &turn1_progress, &tools);
    let with_turn2_tokens = count_history_tokens(&counter, system_prompt, &full_turn2, &tools);
    let newest_tokens = count_history_tokens(&counter, system_prompt, &newest_turn2, &tools);
    assert!(turn1_tokens > newest_tokens);
    assert!(with_turn2_tokens > turn1_tokens);
    let available = turn1_tokens + (with_turn2_tokens - turn1_tokens) / 2;
    assert!(available >= turn1_tokens);
    assert!(available < with_turn2_tokens);
    assert!(available >= newest_tokens);

    let budget = ContextBudget::new(available + 100, 100)
        .with_safety_margin_tokens(0)
        .with_max_tool_output_bytes(cap);
    assert_eq!(budget.available_prompt_tokens().expect("available"), available);

    let endpoint = EndpointConfig::new(format!("{base}/v1"), "secret-token");
    let config = AgentConfig::new(
        endpoint,
        ModelOptions::new("provider/DeepSeek-V4.1-Flash"),
    )
    .with_system_prompt(system_prompt);
    let events = event_log();
    let policy_seen = event_log();
    let mut agent = Agent::builder(config, budget)
        .with_registry(registry)
        .with_observer(RecordingObserver::new(Arc::clone(&events)))
        .with_policy(ScriptedPolicy::new(
            vec![
                ToolDecision::Allow,
                ToolDecision::deny("blocked by policy"),
            ],
            Arc::clone(&policy_seen),
        ))
        .with_session_header("x-opencode-session", "session-thin")
        .with_max_tool_rounds(4)
        .build()
        .expect("build agent");

    let first_report = agent.run_turn("first question").expect("first turn");
    assert_eq!(first_report.outcome.message.content, "first turn answer");
    assert_eq!(
        first_report.outcome.metadata.response_id.as_deref(),
        Some("resp-2")
    );
    assert_eq!(first_report.model_requests, 2);
    assert_eq!(first_report.tool_rounds, 1);
    assert_eq!(first_report.tool_calls_handled, 2);
    assert_eq!(first_report.usage.prompt_tokens, 33);
    assert_eq!(first_report.usage.completion_tokens, 10);
    assert_eq!(first_report.usage.total_tokens, 43);
    assert_eq!(first_report.pruning, ContextPruning::default());
    assert_eq!(host.call_count(), 1);
    assert_eq!(
        policy_seen.lock().expect("policy lock").clone(),
        vec![
            "0:call_1:example_greet".to_owned(),
            "1:call_2:example_greet".to_owned(),
        ]
    );

    let expected_first_events = vec![
        "pruned:0:0".to_owned(),
        "text:calling tools".to_owned(),
        "turn-finished:tool_calls".to_owned(),
        "tool-start:0:call_1:example_greet".to_owned(),
        format!("tool-finish:0:{stored_allowed}:false"),
        "tool-start:1:call_2:example_greet".to_owned(),
        format!("tool-finish:1:{stored_denied}:true"),
        "pruned:0:0".to_owned(),
        "text:first turn answer".to_owned(),
        "turn-finished:stop".to_owned(),
    ];
    assert_eq!(*events.lock().expect("events lock"), expected_first_events);

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    assert!(requests[0].head.starts_with("POST /v1/chat/completions HTTP/1.1"));
    assert!(requests[0].head.contains("Authorization: Bearer secret-token"));
    assert!(requests[0].head.contains("x-opencode-session: session-thin"));
    let first_body = requests[0].json();
    assert_eq!(first_body["model"], "provider/DeepSeek-V4.1-Flash");
    assert_eq!(first_body["stream"], true);
    assert_eq!(first_body["stream_options"]["include_usage"], true);
    let first_roles: Vec<&str> = first_body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(first_roles, vec!["system", "user"]);
    assert_eq!(first_body["messages"][0]["content"], system_prompt);
    assert_eq!(first_body["messages"][1]["content"], "first question");
    assert_eq!(first_body["tools"][0]["function"]["name"], "example_greet");
    let tool_schema = &first_body["tools"][0]["function"]["parameters"];
    assert_eq!(tool_schema["required"], json!(["name"]));

    let second_body = requests[1].json();
    let second_messages = second_body["messages"].as_array().expect("messages");
    let second_roles: Vec<&str> = second_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(
        second_roles,
        vec!["system", "user", "assistant", "tool", "tool"]
    );
    assert_eq!(second_messages[2]["tool_calls"][0]["id"], "call_1");
    assert_eq!(second_messages[2]["tool_calls"][1]["id"], "call_2");
    assert_eq!(second_messages[3]["tool_call_id"], "call_1");
    assert_eq!(second_messages[3]["content"], stored_allowed);
    assert_eq!(second_messages[4]["tool_call_id"], "call_2");
    assert_eq!(second_messages[4]["content"], stored_denied);
    drop(requests);

    let second_report = agent.run_turn("second question").expect("second turn");
    assert_eq!(second_report.outcome.message.content, "second turn answer");
    assert_eq!(second_report.model_requests, 1);
    assert_eq!(second_report.tool_rounds, 0);
    assert_eq!(second_report.tool_calls_handled, 0);
    assert_eq!(second_report.usage.prompt_tokens, 33);
    assert_eq!(second_report.usage.completion_tokens, 8);
    assert_eq!(second_report.usage.total_tokens, 41);
    assert_eq!(second_report.pruning.omitted_turns, 1);
    assert_eq!(
        second_report.pruning.omitted_tokens,
        with_turn2_tokens - newest_tokens
    );

    let observed = events.lock().expect("events lock");
    assert_eq!(
        &observed[expected_first_events.len()..],
        &[
            format!("pruned:1:{}", with_turn2_tokens - newest_tokens),
            "text:second turn answer".to_owned(),
            "turn-finished:stop".to_owned(),
        ]
    );
    drop(observed);

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 3);
    let third_body = requests[2].json();
    let third_messages = third_body["messages"].as_array().expect("messages");
    let third_roles: Vec<&str> = third_messages
        .iter()
        .map(|message| message["role"].as_str().expect("role"))
        .collect();
    assert_eq!(third_roles, vec!["system", "user"]);
    assert_eq!(third_messages[1]["content"], "second question");
    assert_eq!(third_body["tools"][0]["function"]["name"], "example_greet");
    let third_text = third_body.to_string();
    assert!(!third_text.contains("first question"));
    assert!(!third_text.contains("first turn answer"));
    assert!(!third_text.contains("long-prefix-"));
    drop(requests);

    assert_eq!(agent.history().turn_count(), 2);
    assert_eq!(agent.history().turns()[0].user_content(), "first question");
    assert_eq!(
        agent.history().turns()[1].user_content(),
        "second question"
    );
    let tool_results = agent.history().turns()[0].steps()[0].tool_results();
    assert_eq!(tool_results.len(), 2);
    assert_eq!(tool_results[0].tool_call_id, "call_1");
    assert_eq!(tool_results[0].content, stored_allowed);
    assert_eq!(tool_results[1].tool_call_id, "call_2");
    assert_eq!(tool_results[1].content, stored_denied);
    assert_eq!(agent.usage().prompt_tokens, 66);
    assert_eq!(agent.usage().completion_tokens, 18);
    assert_eq!(agent.usage().total_tokens, 84);
    assert_eq!(agent.completed_turns(), 2);
    assert_eq!(agent.tool_definitions().len(), 1);
    assert_eq!(agent.max_tool_rounds(), 4);
}

#[test]
fn public_tokenizer_and_template_surfaces_agree_with_exact_prompt_counters() {
    assert_eq!(
        normalize_model_name("  provider/DeepSeek-V4.1-Flash "),
        "deepseek-v4.1-flash"
    );
    assert_eq!(normalize_model_name("openbmb/MiniCPM5_2B"), "minicpm5-2b");
    assert_eq!(
        infer_model_family("deepseek-ai/DeepSeek-V4.1-Flash"),
        Some(ModelFamily::DeepSeekV41Flash)
    );
    assert_eq!(
        infer_model_family("openbmb/MiniCPM5-2B"),
        Some(ModelFamily::MiniCPM5_2B)
    );
    assert_eq!(infer_model_family("mystery-model"), None);
    verify_deepseek_template().expect("deepseek template integrity");
    verify_minicpm_template().expect("minicpm template integrity");

    let tool = ToolDefinition::new(
        "lookup",
        "looks up a value",
        json!({
            "type": "object",
            "properties": {"query": {"type": "string"}},
            "required": ["query"]
        }),
    );
    let input = PromptInput::new(vec![
        ChatMessage::user("Hello"),
        ChatMessage::assistant("Hi there", None, Vec::new()),
    ])
    .with_system_prompt("You are a test harness.")
    .with_tools(vec![tool]);

    for model in ["deepseek-ai/DeepSeek-V4.1-Flash", "openbmb/MiniCPM5-2B"] {
        let counter = exact_prompt_counter_for_model(model)
            .expect("counter result")
            .expect("exact counter");
        let renderer = prompt_renderer_for_model(model)
            .expect("renderer result")
            .expect("renderer");
        let rendered = renderer.render(&input).expect("render prompt");
        assert!(!rendered.is_empty());
        let token_counter = token_counter_for_model(model).expect("token counter");
        let exact = counter.count_prompt_tokens(&input).expect("exact count");
        assert_eq!(exact, token_counter.count_tokens(&rendered));
        assert!(exact > 0);
    }

    let unknown_counter = exact_prompt_counter_for_model("mystery-model").expect("unknown result");
    assert!(unknown_counter.is_none());
    assert!(
        prompt_renderer_for_model("mystery-model")
            .expect("unknown renderer")
            .is_none()
    );
    let conservative = token_counter_for_model("mystery-model").expect("conservative counter");
    assert_eq!(conservative.count_tokens("abcde"), 5);

    let deepseek = deepseek_tokenizer().expect("deepseek tokenizer");
    let ids = deepseek.encode("Hello, harness!", false);
    assert_eq!(deepseek.decode(&ids, true), "Hello, harness!");
    assert_eq!(deepseek.token_count("Hello, harness!", false), ids.len());
    assert!(deepseek.vocab_size() > 100_000);
    let deepseek_renderer = DeepSeekRenderer::new().expect("deepseek renderer");
    let rendered_deepseek = deepseek_renderer.render(&input).expect("render deepseek");
    assert!(rendered_deepseek.starts_with("<｜begin▁of▁sentence｜>"));
    let deepseek_counter = deepseek_exact_prompt_counter().expect("deepseek counter");
    assert_eq!(
        deepseek_counter.count(&input).expect("count"),
        deepseek_counter
            .count_prompt_tokens(&input)
            .expect("count trait")
    );

    let minicpm = minicpm_tokenizer().expect("minicpm tokenizer");
    assert!(minicpm.vocab_size() > 100_000);
    let minicpm_renderer = MiniCpmRenderer::new().expect("minicpm renderer");
    let rendered_minicpm = minicpm_renderer.render(&input).expect("render minicpm");
    assert!(rendered_minicpm.starts_with("<s>"));

    let drop_thinking_input = PromptInput::new(vec![ChatMessage::user("Hello")])
        .with_template_options(TemplateOptions {
            drop_thinking: Some(true),
            ..TemplateOptions::default()
        });
    assert!(matches!(
        minicpm_renderer.render(&drop_thinking_input),
        Err(PromptError::UnsupportedOption {
            option: "drop_thinking",
            ..
        })
    ));

    let bad_effort_input = PromptInput::new(vec![ChatMessage::user("Hello")]).with_template_options(
        TemplateOptions {
            reasoning_effort: Some("extreme".to_owned()),
            ..TemplateOptions::default()
        },
    );
    assert!(matches!(
        deepseek_renderer.render(&bad_effort_input),
        Err(PromptError::UnsupportedOption {
            option: "reasoning_effort",
            ..
        })
    ));

    let disabled_generation = PromptInput::new(vec![ChatMessage::user("Hello")])
        .with_template_options(TemplateOptions {
            add_generation_prompt: false,
            ..TemplateOptions::default()
        });
    assert!(matches!(
        deepseek_renderer.render(&disabled_generation),
        Err(PromptError::UnsupportedOption {
            option: "add_generation_prompt",
            ..
        })
    ));
    assert!(matches!(
        minicpm_renderer.render(&disabled_generation),
        Err(PromptError::UnsupportedOption {
            option: "add_generation_prompt",
            ..
        })
    ));
}
