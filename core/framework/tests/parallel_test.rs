use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown as SocketShutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use framework::{
    Agent, AgentConfig, AgentError, CancellationToken, ContextBudget, ContextPruning,
    EndpointConfig, ModelOptions, Observer, PendingToolCall, Tool, ToolDecision, ToolPolicy,
    ToolRegistry, ToolResult, TurnMetadata, default_max_parallel_tools,
};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
struct CapturedRequest {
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
            chunk_size: 64,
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
            return CapturedRequest { body };
        }
        match stream.read(&mut temp) {
            Ok(0) | Err(_) => {
                return CapturedRequest { body: Vec::new() };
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

fn text_events(content: &str) -> Vec<Value> {
    vec![
        json!({"choices": [{"index": 0, "delta": {"content": content}}]}),
        json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}),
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

fn spawn_tool_turn_server(
    calls: &[(&str, &str, &str)],
) -> (String, Arc<Mutex<Vec<CapturedRequest>>>) {
    let mut call_events = tool_call_events(calls);
    call_events.push(usage_event(2, 1));
    let mut final_events = text_events("done");
    final_events.push(usage_event(3, 1));
    spawn_server(vec![
        ResponseSpec::sse(call_events),
        ResponseSpec::sse(final_events),
    ])
}

fn config_for(base_url: &str) -> AgentConfig {
    let endpoint = EndpointConfig::new(format!("{base_url}/v1"), "secret-token");
    AgentConfig::new(endpoint, ModelOptions::new("deepseek-v4.1-flash"))
}

fn generous_budget() -> ContextBudget {
    ContextBudget::new(100_000, 1_000)
}

fn event_log() -> Arc<Mutex<Vec<String>>> {
    Arc::new(Mutex::new(Vec::new()))
}

type ToolBehavior = dyn Fn(&Value) -> ToolResult + Send + Sync;

struct CallbackTool {
    name: &'static str,
    parallel_safe: bool,
    behavior: Arc<ToolBehavior>,
}

impl CallbackTool {
    fn new(
        name: &'static str,
        parallel_safe: bool,
        behavior: impl Fn(&Value) -> ToolResult + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            parallel_safe,
            behavior: Arc::new(behavior),
        }
    }
}

impl Tool for CallbackTool {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "test callback tool"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "label": {"type": "string"}
            }
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        (self.behavior)(arguments)
    }

    fn parallel_safe(&self) -> bool {
        self.parallel_safe
    }
}

fn label_of(arguments: &Value) -> String {
    arguments
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or("none")
        .to_owned()
}

struct RecordingPolicy {
    decisions: VecDeque<ToolDecision>,
    seen: Arc<Mutex<Vec<String>>>,
    trace: Option<Arc<Mutex<Vec<String>>>>,
}

impl RecordingPolicy {
    fn new(decisions: Vec<ToolDecision>, seen: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            decisions: decisions.into(),
            seen,
            trace: None,
        }
    }

    fn with_trace(mut self, trace: Arc<Mutex<Vec<String>>>) -> Self {
        self.trace = Some(trace);
        self
    }
}

impl ToolPolicy for RecordingPolicy {
    fn decide(&mut self, call: &PendingToolCall) -> ToolDecision {
        self.seen.lock().expect("policy lock").push(format!(
            "{}:{}:{}",
            call.index, call.id, call.name
        ));
        if let Some(trace) = &self.trace {
            trace
                .lock()
                .expect("trace lock")
                .push(format!("policy:{}:{}", call.index, call.name));
        }
        self.decisions.pop_front().unwrap_or(ToolDecision::Allow)
    }
}

struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            open: Mutex::new(false),
            cv: Condvar::new(),
        })
    }

    fn open(&self) {
        *self.open.lock().expect("gate lock") = true;
        self.cv.notify_all();
    }

    fn wait(&self, timeout: Duration) -> bool {
        let guard = self.open.lock().expect("gate lock");
        let (guard, _) = self
            .cv
            .wait_timeout_while(guard, timeout, |open| !*open)
            .expect("gate wait");
        *guard
    }
}

struct RecordingObserver {
    events: Arc<Mutex<Vec<String>>>,
    trace: Option<Arc<Mutex<Vec<String>>>>,
    thread_ids: Arc<Mutex<Vec<ThreadId>>>,
    cancel_on_start: Option<CancellationToken>,
    signal_on_finish: Option<(String, Arc<Gate>)>,
}

impl RecordingObserver {
    fn new(events: Arc<Mutex<Vec<String>>>) -> Self {
        Self {
            events,
            trace: None,
            thread_ids: Arc::new(Mutex::new(Vec::new())),
            cancel_on_start: None,
            signal_on_finish: None,
        }
    }

    fn with_trace(mut self, trace: Arc<Mutex<Vec<String>>>) -> Self {
        self.trace = Some(trace);
        self
    }

    fn with_cancel_on_start(mut self, token: CancellationToken) -> Self {
        self.cancel_on_start = Some(token);
        self
    }

    fn with_signal_on_finish(mut self, name: &str, gate: Arc<Gate>) -> Self {
        self.signal_on_finish = Some((name.to_owned(), gate));
        self
    }

    fn thread_ids(&self) -> Arc<Mutex<Vec<ThreadId>>> {
        Arc::clone(&self.thread_ids)
    }

    fn record(&self, event: String) {
        self.thread_ids
            .lock()
            .expect("thread ids lock")
            .push(thread::current().id());
        self.events.lock().expect("events lock").push(event);
    }

    fn trace(&self, event: String) {
        if let Some(trace) = &self.trace {
            trace.lock().expect("trace lock").push(event);
        }
    }
}

impl Observer for RecordingObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.record(format!("text:{delta}"));
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        self.record(format!("start:{}:{}", call.index, call.name));
        self.trace(format!("start:{}:{}", call.index, call.name));
        if let Some(token) = &self.cancel_on_start {
            token.cancel();
        }
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        self.record(format!(
            "finish:{}:{}:{}",
            call.index, result.content, result.is_error
        ));
        self.trace(format!(
            "finish:{}:{}:{}",
            call.index, result.content, result.is_error
        ));
        if let Some((name, gate)) = &self.signal_on_finish {
            if call.name == *name {
                gate.open();
            }
        }
    }

    fn on_turn_finished(&mut self, _metadata: &TurnMetadata) {
        self.record("turn-finished".to_owned());
    }

    fn on_context_pruned(&mut self, _pruning: &ContextPruning) {
        self.record("pruned".to_owned());
    }
}

fn assert_observer_on_agent_thread(thread_ids: &Arc<Mutex<Vec<ThreadId>>>, agent: ThreadId) {
    let ids = thread_ids.lock().expect("thread ids lock");
    assert!(!ids.is_empty());
    assert!(ids.iter().all(|thread_id| *thread_id == agent));
}

#[test]
fn mixed_batch_preserves_model_order_and_dispatch_safety() {
    let calls = [
        ("call_p0", "p_echo", "{\"label\":\"p0\"}"),
        ("call_s1", "s_echo", "{\"label\":\"s1\"}"),
        ("call_p2", "p_echo", "{\"label\":\"p2\"}"),
        ("call_denied", "p_echo", "{\"label\":\"denied\"}"),
    ];
    let (base, captured) = spawn_tool_turn_server(&calls);
    let trace = event_log();
    let executions = event_log();
    let threads: Arc<Mutex<HashMap<String, ThreadId>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let mut registry = ToolRegistry::new();
    for parallel_safe in [true, false] {
        let prefix = if parallel_safe { "p" } else { "s" };
        let name = if parallel_safe {
            "p_echo"
        } else {
            "s_echo"
        };
        let trace = Arc::clone(&trace);
        let executions = Arc::clone(&executions);
        let threads = Arc::clone(&threads);
        registry
            .register(CallbackTool::new(
                name,
                parallel_safe,
                move |arguments| {
                    let label = label_of(arguments);
                    executions.lock().expect("exec lock").push(format!("{prefix}:{label}"));
                    threads
                        .lock()
                        .expect("threads lock")
                        .insert(label.clone(), thread::current().id());
                    trace
                        .lock()
                        .expect("trace lock")
                        .push(format!("exec:{prefix}:{label}"));
                    ToolResult::success(format!("{prefix}:{label}"))
                },
            ))
            .expect("register tool");
    }
    let policy_seen = event_log();
    let observer_events = event_log();
    let observer = RecordingObserver::new(Arc::clone(&observer_events))
        .with_trace(Arc::clone(&trace));
    let thread_ids = observer.thread_ids();
    let config = config_for(&base);
    let agent_thread = thread::current().id();
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(observer)
        .with_policy(
            RecordingPolicy::new(
                vec![
                    ToolDecision::Allow,
                    ToolDecision::Allow,
                    ToolDecision::Allow,
                    ToolDecision::deny("blocked"),
                ],
                Arc::clone(&policy_seen),
            )
            .with_trace(Arc::clone(&trace)),
        )
        .with_max_parallel_tools(2)
        .build()
        .expect("build agent");

    let report = agent.run_turn("run mixed batch").expect("turn");
    assert_eq!(report.outcome.message.content, "done");
    assert_eq!(report.model_requests, 2);
    assert_eq!(report.tool_rounds, 1);
    assert_eq!(report.tool_calls_handled, 4);

    assert_eq!(
        *policy_seen.lock().expect("policy lock"),
        vec![
            "0:call_p0:p_echo".to_owned(),
            "1:call_s1:s_echo".to_owned(),
            "2:call_p2:p_echo".to_owned(),
            "3:call_denied:p_echo".to_owned(),
        ]
    );

    let observed_trace = trace.lock().expect("trace lock").clone();
    let first_execution = observed_trace
        .iter()
        .position(|event| event.starts_with("exec:"))
        .expect("tool execution");
    let prefix = &observed_trace[..first_execution];
    let policy_prefix: Vec<&str> = prefix
        .iter()
        .filter(|event| event.starts_with("policy:"))
        .map(String::as_str)
        .collect();
    let start_prefix: Vec<&str> = prefix
        .iter()
        .filter(|event| event.starts_with("start:"))
        .map(String::as_str)
        .collect();
    assert_eq!(
        policy_prefix,
        vec![
            "policy:0:p_echo",
            "policy:1:s_echo",
            "policy:2:p_echo",
            "policy:3:p_echo",
        ]
    );
    assert_eq!(
        start_prefix,
        vec![
            "start:0:p_echo",
            "start:1:s_echo",
            "start:2:p_echo",
            "start:3:p_echo",
        ]
    );
    assert_eq!(prefix.len(), 8);

    let captured_threads = threads.lock().expect("threads lock");
    assert_ne!(captured_threads["p0"], agent_thread);
    assert_ne!(captured_threads["p2"], agent_thread);
    assert_eq!(captured_threads["s1"], agent_thread);
    assert!(!captured_threads.contains_key("denied"));

    let history = agent.history();
    let results = history.turns()[0].steps()[0].tool_results();
    let result_ids: Vec<&str> = results
        .iter()
        .map(|result| result.tool_call_id.as_str())
        .collect();
    assert_eq!(
        result_ids,
        vec!["call_p0", "call_s1", "call_p2", "call_denied"]
    );
    assert_eq!(results[0].content, "p:p0");
    assert_eq!(results[1].content, "s:s1");
    assert_eq!(results[2].content, "p:p2");
    assert_eq!(results[3].content, "tool call denied: blocked");

    let requests = captured.lock().expect("captured lock");
    assert_eq!(requests.len(), 2);
    let second_body = requests[1].json();
    let tool_messages: Vec<&Value> = second_body["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .filter(|message| message["role"].as_str() == Some("tool"))
        .collect();
    let wire_ids: Vec<&str> = tool_messages
        .iter()
        .map(|message| message["tool_call_id"].as_str().expect("tool call id"))
        .collect();
    assert_eq!(
        wire_ids,
        vec!["call_p0", "call_s1", "call_p2", "call_denied"]
    );
    assert_observer_on_agent_thread(&thread_ids, agent_thread);
    let events = observer_events.lock().expect("events lock");
    assert!(events
        .iter()
        .any(|event| event == "finish:3:tool call denied: blocked:true"));
}

struct ProbeState {
    active: usize,
    max_active: usize,
    met_two: bool,
    completed: usize,
}

struct ConcurrencyProbe {
    state: Mutex<ProbeState>,
    cv: Condvar,
}

impl ConcurrencyProbe {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ProbeState {
                active: 0,
                max_active: 0,
                met_two: false,
                completed: 0,
            }),
            cv: Condvar::new(),
        })
    }

    fn run(&self, wait_for_two: bool) -> bool {
        let mut state = self.state.lock().expect("probe lock");
        state.active += 1;
        state.max_active = state.max_active.max(state.active);
        if state.active >= 2 {
            state.met_two = true;
            self.cv.notify_all();
        }
        if wait_for_two {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !state.met_two && Instant::now() < deadline {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let (guard, _) = self
                    .cv
                    .wait_timeout(state, remaining)
                    .expect("probe wait");
                state = guard;
            }
        }
        let met = state.met_two;
        state.active -= 1;
        state.completed += 1;
        self.cv.notify_all();
        met
    }

    fn snapshot(&self) -> (usize, usize, bool) {
        let state = self.state.lock().expect("probe lock");
        (state.max_active, state.completed, state.met_two)
    }
}

#[test]
fn parallel_safe_calls_are_bounded_and_run_concurrently() {
    let calls: Vec<(String, &'static str, String)> = (0..5)
        .map(|index| {
            (
                format!("call_{index}"),
                "probe",
                format!("{{\"label\":\"{index}\"}}"),
            )
        })
        .collect();
    let call_refs: Vec<(&str, &str, &str)> = calls
        .iter()
        .map(|(id, name, arguments)| (id.as_str(), *name, arguments.as_str()))
        .collect();
    let (base, _captured) = spawn_tool_turn_server(&call_refs);
    let probe = ConcurrencyProbe::new();
    let probe_for_tool = Arc::clone(&probe);
    let mut registry = ToolRegistry::new();
    registry
        .register(CallbackTool::new("probe", true, move |arguments| {
            let label = label_of(arguments);
            let index: usize = label.parse().expect("label index");
            let met = probe_for_tool.run(index < 2);
            if index < 2 && !met {
                return ToolResult::error("did not reach concurrency two");
            }
            ToolResult::success(format!("probe:{label}"))
        }))
        .expect("register probe");
    let config = config_for(&base);
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(2)
        .build()
        .expect("build agent");

    let report = agent.run_turn("probe concurrency").expect("turn");
    assert_eq!(report.tool_calls_handled, 5);
    let (max_active, completed, met_two) = probe.snapshot();
    assert_eq!(max_active, 2);
    assert_eq!(completed, 5);
    assert!(met_two);
    let results = agent.history().turns()[0].steps()[0].tool_results();
    assert_eq!(results.len(), 5);
    for (index, result) in results.iter().enumerate() {
        assert_eq!(result.tool_call_id, format!("call_{index}"));
        assert_eq!(result.content, format!("probe:{index}"));
    }
}

#[test]
fn max_parallel_tools_one_serializes_parallel_safe_calls() {
    let calls = [
        ("call_a", "probe", "{\"label\":\"0\"}"),
        ("call_b", "probe", "{\"label\":\"1\"}"),
        ("call_c", "probe", "{\"label\":\"2\"}"),
    ];
    let (base, _captured) = spawn_tool_turn_server(&calls);
    let probe = ConcurrencyProbe::new();
    let probe_for_tool = Arc::clone(&probe);
    let mut registry = ToolRegistry::new();
    registry
        .register(CallbackTool::new("probe", true, move |arguments| {
            let _ = probe_for_tool.run(false);
            ToolResult::success(format!("probe:{}", label_of(arguments)))
        }))
        .expect("register probe");
    let config = config_for(&base);
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(1)
        .build()
        .expect("build agent");

    let report = agent.run_turn("bounded one").expect("turn");
    assert_eq!(report.tool_calls_handled, 3);
    let (max_active, completed, _) = probe.snapshot();
    assert_eq!(max_active, 1);
    assert_eq!(completed, 3);
}

#[test]
fn parallel_completion_events_reach_observer_while_slow_tool_runs() {
    let calls = [
        ("call_slow", "slow", "{\"label\":\"slow\"}"),
        ("call_fast", "fast", "{\"label\":\"fast\"}"),
    ];
    let (base, _captured) = spawn_tool_turn_server(&calls);
    let gate = Gate::new();
    let slow_gate = Arc::clone(&gate);
    let mut registry = ToolRegistry::new();
    registry
        .register(CallbackTool::new("slow", true, move |_arguments| {
            if slow_gate.wait(Duration::from_secs(5)) {
                ToolResult::success("slow done")
            } else {
                ToolResult::error("timed out waiting for fast completion")
            }
        }))
        .expect("register slow");
    registry
        .register(CallbackTool::new("fast", true, |_arguments| {
            ToolResult::success("fast done")
        }))
        .expect("register fast");
    let events = event_log();
    let observer = RecordingObserver::new(Arc::clone(&events))
        .with_signal_on_finish("fast", Arc::clone(&gate));
    let thread_ids = observer.thread_ids();
    let config = config_for(&base);
    let agent_thread = thread::current().id();
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(observer)
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(2)
        .build()
        .expect("build agent");

    let report = agent.run_turn("realtime").expect("turn");
    assert_eq!(report.tool_calls_handled, 2);
    let results = agent.history().turns()[0].steps()[0].tool_results();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].tool_call_id, "call_slow");
    assert_eq!(results[0].content, "slow done");
    assert_eq!(results[1].tool_call_id, "call_fast");
    assert_eq!(results[1].content, "fast done");
    let finishes: Vec<String> = events
        .lock()
        .expect("events lock")
        .iter()
        .filter(|event| event.starts_with("finish:"))
        .cloned()
        .collect();
    assert_eq!(
        finishes,
        vec![
            "finish:1:fast done:false".to_owned(),
            "finish:0:slow done:false".to_owned(),
        ]
    );
    assert_observer_on_agent_thread(&thread_ids, agent_thread);
}

#[test]
fn tool_panics_become_error_results_for_parallel_and_serial_calls() {
    let calls = [
        ("call_pboom", "p_boom", "{\"label\":\"pboom\"}"),
        ("call_sboom", "s_boom", "{\"label\":\"sboom\"}"),
        ("call_ok", "p_ok", "{\"label\":\"ok\"}"),
    ];
    let (base, _captured) = spawn_tool_turn_server(&calls);
    let mut registry = ToolRegistry::new();
    registry
        .register(CallbackTool::new("p_boom", true, |_arguments| {
            panic!("parallel boom");
        }))
        .expect("register p_boom");
    registry
        .register(CallbackTool::new("s_boom", false, |_arguments| {
            panic!("serial boom");
        }))
        .expect("register s_boom");
    registry
        .register(CallbackTool::new("p_ok", true, |_arguments| {
            ToolResult::success("ok")
        }))
        .expect("register p_ok");
    let config = config_for(&base);
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(2)
        .build()
        .expect("build agent");

    let report = agent.run_turn("panic").expect("turn survives panics");
    assert_eq!(report.outcome.message.content, "done");
    assert_eq!(report.tool_calls_handled, 3);
    let results = agent.history().turns()[0].steps()[0].tool_results();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].tool_call_id, "call_pboom");
    assert_eq!(results[1].tool_call_id, "call_sboom");
    assert_eq!(results[2].tool_call_id, "call_ok");
    assert_eq!(results[2].content, "ok");
    assert!(results[0].content.contains("panicked"));
    assert!(results[1].content.contains("panicked"));
    assert_eq!(results[0].content, "p_boom: tool execution panicked");
    assert_eq!(results[1].content, "s_boom: tool execution panicked");
}

#[test]
fn cancellation_during_parallel_batch_stops_new_jobs_and_rolls_back() {
    let calls = [
        ("call_first", "first", "{\"label\":\"first\"}"),
        ("call_second", "second", "{\"label\":\"second\"}"),
    ];
    let (base, captured) = spawn_tool_turn_server(&calls);
    let token = CancellationToken::new();
    let gate = Gate::new();
    let executed = Arc::new(Mutex::new(Vec::<String>::new()));
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let first_gate = Arc::clone(&gate);
    let first_executed = Arc::clone(&executed);
    let second_executed = Arc::clone(&executed);
    let mut registry = ToolRegistry::new();
    registry
        .register(CallbackTool::new("first", true, move |arguments| {
            first_executed
                .lock()
                .expect("executed lock")
                .push(label_of(arguments));
            let _ = started_tx.send(());
            if first_gate.wait(Duration::from_secs(5)) {
                ToolResult::success("first done")
            } else {
                ToolResult::error("timed out waiting for cancellation")
            }
        }))
        .expect("register first");
    registry
        .register(CallbackTool::new("second", true, move |arguments| {
            second_executed
                .lock()
                .expect("executed lock")
                .push(label_of(arguments));
            ToolResult::success("second done")
        }))
        .expect("register second");
    let cancel_token = token.clone();
    let cancel_gate = Arc::clone(&gate);
    let coordinator = thread::spawn(move || {
        let _ = started_rx.recv_timeout(Duration::from_secs(5));
        cancel_token.cancel();
        cancel_gate.open();
    });
    let events = event_log();
    let thread_ids = {
        let observer = RecordingObserver::new(Arc::clone(&events));
        let ids = observer.thread_ids();
        let config = config_for(&base);
        let mut agent = Agent::builder(config, generous_budget())
            .with_registry(registry)
            .with_observer(observer)
            .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
            .with_cancellation_token(token)
            .with_max_parallel_tools(1)
            .build()
            .expect("build agent");
        let error = agent.run_turn("cancel").expect_err("cancelled");
        assert!(error.is_cancelled());
        assert_eq!(agent.history().turn_count(), 0);
        assert_eq!(agent.completed_turns(), 0);
        assert_eq!(captured.lock().expect("captured lock").len(), 1);
        ids
    };
    coordinator.join().expect("coordinator join");
    assert_eq!(*executed.lock().expect("executed lock"), vec!["first"]);
    let observed = events.lock().expect("events lock");
    assert!(observed.iter().any(|event| event == "start:0:first"));
    assert!(observed.iter().any(|event| event == "start:1:second"));
    assert!(!observed.iter().any(|event| event.starts_with("finish:")));
    let agent_thread = thread::current().id();
    let ids = thread_ids.lock().expect("thread ids lock");
    assert!(ids.iter().all(|thread_id| *thread_id == agent_thread));
}

#[test]
fn cancellation_from_start_observer_prevents_parallel_dispatch() {
    let calls = [
        ("call_a", "p_echo", "{\"label\":\"a\"}"),
        ("call_b", "p_echo", "{\"label\":\"b\"}"),
    ];
    let (base, captured) = spawn_tool_turn_server(&calls);
    let token = CancellationToken::new();
    let executed = Arc::new(AtomicUsize::new(0));
    let executed_for_tool = Arc::clone(&executed);
    let mut registry = ToolRegistry::new();
    registry
        .register(CallbackTool::new("p_echo", true, move |arguments| {
            executed_for_tool.fetch_add(1, Ordering::SeqCst);
            ToolResult::success(label_of(arguments))
        }))
        .expect("register p_echo");
    let events = event_log();
    let observer = RecordingObserver::new(Arc::clone(&events))
        .with_cancel_on_start(token.clone());
    let policy_seen = event_log();
    let config = config_for(&base);
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(observer)
        .with_policy(RecordingPolicy::new(Vec::new(), Arc::clone(&policy_seen)))
        .with_cancellation_token(token)
        .build()
        .expect("build agent");

    let error = agent.run_turn("cancel start").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(executed.load(Ordering::SeqCst), 0);
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
    assert_eq!(
        *policy_seen.lock().expect("policy lock"),
        vec!["0:call_a:p_echo".to_owned()]
    );
    let observed = events.lock().expect("events lock");
    assert!(observed.iter().any(|event| event == "start:0:p_echo"));
    assert!(!observed.iter().any(|event| event == "start:1:p_echo"));
}

#[test]
fn max_parallel_tools_defaults_to_available_parallelism_and_validates() {
    let expected = thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1);
    assert_eq!(default_max_parallel_tools(), expected);
    let config = config_for("http://127.0.0.1:1");
    let agent = Agent::builder(config.clone(), generous_budget())
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .build()
        .expect("default agent");
    assert_eq!(agent.max_parallel_tools(), expected);
    let configured = Agent::builder(config.clone(), generous_budget())
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(4)
        .build()
        .expect("configured agent");
    assert_eq!(configured.max_parallel_tools(), 4);
    let error = Agent::builder(config, generous_budget())
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(0)
        .build()
        .expect_err("zero parallel tools");
    match error {
        AgentError::Config { message } => assert!(message.contains("max_parallel_tools")),
        other => panic!("expected config error, got {other:?}"),
    }
}

type CancellableBehavior = dyn Fn(&Value, &CancellationToken) -> ToolResult + Send + Sync;

struct CancellableCallbackTool {
    name: &'static str,
    parallel_safe: bool,
    behavior: Arc<CancellableBehavior>,
}

impl CancellableCallbackTool {
    fn new(
        name: &'static str,
        parallel_safe: bool,
        behavior: impl Fn(&Value, &CancellationToken) -> ToolResult + Send + Sync + 'static,
    ) -> Self {
        Self {
            name,
            parallel_safe,
            behavior: Arc::new(behavior),
        }
    }
}

impl Tool for CancellableCallbackTool {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "test cancellable callback tool"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "label": {"type": "string"}
            }
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        (self.behavior)(arguments, &CancellationToken::new())
    }

    fn execute_cancellable(
        &self,
        arguments: &Value,
        cancellation: &CancellationToken,
    ) -> ToolResult {
        (self.behavior)(arguments, cancellation)
    }

    fn parallel_safe(&self) -> bool {
        self.parallel_safe
    }
}

#[test]
fn parallel_tool_observes_cancellation_and_suppresses_late_result() {
    let calls = [
        ("call_first", "cancel_first", "{\"label\":\"first\"}"),
        ("call_second", "second", "{\"label\":\"second\"}"),
    ];
    let (base, captured) = spawn_tool_turn_server(&calls);
    let token = CancellationToken::new();
    let observed = Arc::new(Mutex::new(Vec::<String>::new()));
    let observed_first = Arc::clone(&observed);
    let observed_second = Arc::clone(&observed);
    let mut registry = ToolRegistry::new();
    registry
        .register(CancellableCallbackTool::new(
            "cancel_first",
            true,
            move |_arguments, cancellation| {
                observed_first
                    .lock()
                    .expect("observed lock")
                    .push(format!("entry:{}", cancellation.is_cancelled()));
                cancellation.cancel();
                observed_first
                    .lock()
                    .expect("observed lock")
                    .push(format!("after-cancel:{}", cancellation.is_cancelled()));
                ToolResult::success("late first")
            },
        ))
        .expect("register cancel_first");
    registry
        .register(CancellableCallbackTool::new(
            "second",
            true,
            move |_arguments, _cancellation| {
                observed_second
                    .lock()
                    .expect("observed lock")
                    .push("second".to_owned());
                ToolResult::success("second done")
            },
        ))
        .expect("register second");
    let events = event_log();
    let config = config_for(&base);
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_observer(RecordingObserver::new(Arc::clone(&events)))
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_cancellation_token(token)
        .with_max_parallel_tools(1)
        .build()
        .expect("build agent");

    let error = agent.run_turn("cancel from tool").expect_err("cancelled");
    assert!(error.is_cancelled());
    assert_eq!(agent.history().turn_count(), 0);
    assert_eq!(agent.completed_turns(), 0);
    assert_eq!(captured.lock().expect("captured lock").len(), 1);
    assert_eq!(
        *observed.lock().expect("observed lock"),
        vec!["entry:false".to_owned(), "after-cancel:true".to_owned()]
    );
    let observed_events = events.lock().expect("events lock");
    assert!(observed_events.iter().any(|event| event == "start:0:cancel_first"));
    assert!(observed_events.iter().any(|event| event == "start:1:second"));
    assert!(!observed_events.iter().any(|event| event.starts_with("finish:")));
}

#[test]
fn cancellable_parallel_tool_panics_become_error_results() {
    let calls = [
        ("call_pboom", "p_boom", "{\"label\":\"pboom\"}"),
        ("call_ok", "p_ok", "{\"label\":\"ok\"}"),
    ];
    let (base, _captured) = spawn_tool_turn_server(&calls);
    let mut registry = ToolRegistry::new();
    registry
        .register(CancellableCallbackTool::new(
            "p_boom",
            true,
            |_arguments, _cancellation| panic!("cancellable parallel boom"),
        ))
        .expect("register p_boom");
    registry
        .register(CancellableCallbackTool::new(
            "p_ok",
            true,
            |_arguments, _cancellation| ToolResult::success("ok"),
        ))
        .expect("register p_ok");
    let config = config_for(&base);
    let mut agent = Agent::builder(config, generous_budget())
        .with_registry(registry)
        .with_policy(RecordingPolicy::new(Vec::new(), event_log()))
        .with_max_parallel_tools(2)
        .build()
        .expect("build agent");

    let report = agent.run_turn("panic").expect("turn survives panic");
    assert_eq!(report.outcome.message.content, "done");
    assert_eq!(report.tool_calls_handled, 2);
    let results = agent.history().turns()[0].steps()[0].tool_results();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].tool_call_id, "call_pboom");
    assert_eq!(results[0].content, "p_boom: tool execution panicked");
    assert_eq!(results[1].tool_call_id, "call_ok");
    assert_eq!(results[1].content, "ok");
}
