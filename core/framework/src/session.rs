use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fmt;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use framework::{
    Agent, AgentConfig, AgentError, BuildInfo, BuildInfoTool, ContextBudget, ContextPruning,
    EndpointConfig, ModelOptions, Observer, PendingToolCall, StepNotification,
    StepNotificationSource, SyntheticEvent, ToolDecision, ToolPolicy, ToolRegistry, ToolResult,
    TurnMetadata, TurnReport, UsageMetadata,
};
use framework_core::{CancellationToken, CommonConfig};
use serde_json::{Map, Value, json};

use crate::editor::{Editor, Tty};
use crate::input::{IdlePollResult, LineInput, ReadOutcome, StdinInput, WakePipe};
use crate::redaction::{Redactor, StreamRedactor};
use crate::render::{PromptMode, Renderer};
use crate::signal::{Shutdown, ShutdownMonitor, ShutdownState, shutdown_notice};
use crate::stats::{
    SessionStats, format_assistant_step, format_context_pruning, format_session_summary,
    format_tool_step,
};
use crate::theme::{self, ColorProbe, Theme};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionError {
    message: String,
}

impl SessionError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SessionError {}

pub struct AllowAllPolicy;

impl ToolPolicy for AllowAllPolicy {
    fn decide(&mut self, _call: &PendingToolCall) -> ToolDecision {
        ToolDecision::Allow
    }
}

struct BoxedPolicy(Box<dyn ToolPolicy>);

impl ToolPolicy for BoxedPolicy {
    fn decide(&mut self, call: &PendingToolCall) -> ToolDecision {
        self.0.decide(call)
    }
}

pub const EVENT_TEXT: i32 = 0;
pub const EVENT_REASONING: i32 = 1;
pub const EVENT_TOOL_CALL_STARTED: i32 = 2;
pub const EVENT_TOOL_CALL_FINISHED: i32 = 3;
pub const EVENT_TURN_FINISHED: i32 = 4;
pub const EVENT_CONTEXT_PRUNED: i32 = 5;

pub trait ObserverTee {
    fn on_event(&mut self, event_type: i32, payload: &Value);
}

impl<F> ObserverTee for F
where
    F: FnMut(i32, &Value),
{
    fn on_event(&mut self, event_type: i32, payload: &Value) {
        self(event_type, payload);
    }
}

pub trait ExternalMessageProvider {
    fn next_message(&mut self) -> Result<Option<SyntheticEvent>, String>;

    fn acknowledge(&mut self, message_id: &str) -> Result<(), String>;

    fn bind_wake(&mut self, wake_fd: libc::c_int) -> Result<bool, String> {
        let _ = wake_fd;
        Ok(false)
    }
}

#[derive(Clone)]
pub struct ExternalMessageHandle {
    provider: Rc<RefCell<Box<dyn ExternalMessageProvider>>>,
}

impl ExternalMessageHandle {
    pub fn new(provider: impl ExternalMessageProvider + 'static) -> Self {
        Self::from_boxed(Box::new(provider))
    }

    fn from_boxed(provider: Box<dyn ExternalMessageProvider>) -> Self {
        Self {
            provider: Rc::new(RefCell::new(provider)),
        }
    }

    pub fn next_message(&self) -> Result<Option<SyntheticEvent>, String> {
        self.provider.borrow_mut().next_message()
    }

    pub fn acknowledge(&self, message_id: &str) -> Result<(), String> {
        self.provider.borrow_mut().acknowledge(message_id)
    }

    pub fn bind_wake(&self, wake_fd: libc::c_int) -> Result<bool, String> {
        self.provider.borrow_mut().bind_wake(wake_fd)
    }
}

pub struct ExternalNotificationSource {
    provider: ExternalMessageHandle,
    redactor: Redactor,
    unacked: HashSet<String>,
    buffered: Vec<StepNotification>,
}

impl ExternalNotificationSource {
    pub fn new(provider: ExternalMessageHandle, redactor: Redactor) -> Self {
        Self {
            provider,
            redactor,
            unacked: HashSet::new(),
            buffered: Vec::new(),
        }
    }
}

impl StepNotificationSource for ExternalNotificationSource {
    fn poll_notifications(&mut self) -> Result<Vec<StepNotification>, String> {
        if !self.buffered.is_empty() {
            let batch = std::mem::take(&mut self.buffered);
            for notification in &batch {
                self.unacked.insert(notification.ack_id().to_owned());
            }
            return Ok(batch);
        }
        let mut batch = Vec::new();
        let mut batch_ids = HashSet::new();
        loop {
            match self.provider.next_message() {
                Ok(Some(event)) => {
                    let original_id = event.id().to_owned();
                    if self.unacked.contains(&original_id)
                        || !batch_ids.insert(original_id.clone())
                    {
                        break;
                    }
                    let redacted = match redact_synthetic_event(&self.redactor, &event) {
                        Ok(redacted) => redacted,
                        Err(message) => {
                            self.buffered = batch;
                            return Err(self.redactor.redact(&message));
                        }
                    };
                    batch.push(StepNotification::new(redacted, original_id));
                }
                Ok(None) => break,
                Err(message) => {
                    self.buffered = batch;
                    return Err(self.redactor.redact(&message));
                }
            }
        }
        for notification in &batch {
            self.unacked.insert(notification.ack_id().to_owned());
        }
        Ok(batch)
    }

    fn acknowledge_notification(&mut self, ack_id: &str) -> Result<(), String> {
        match self.provider.acknowledge(ack_id) {
            Ok(()) => {
                self.unacked.remove(ack_id);
                Ok(())
            }
            Err(message) => Err(self.redactor.redact(&message)),
        }
    }
}

pub struct SessionRequest {
    pub config: CommonConfig,
    pub registry: ToolRegistry,
    pub policy: Box<dyn ToolPolicy>,
    pub initial_context: String,
    pub program_label: String,
    pub one_shot_prompt: Option<String>,
    pub redaction_secrets: Vec<String>,
    pub observer_tee: Option<Box<dyn ObserverTee>>,
    pub build_info: Option<BuildInfo>,
    pub external_messages: Option<Box<dyn ExternalMessageProvider>>,
}

impl SessionRequest {
    pub fn new(
        config: CommonConfig,
        registry: ToolRegistry,
        policy: impl ToolPolicy + 'static,
        initial_context: impl Into<String>,
        program_label: impl Into<String>,
    ) -> Self {
        Self {
            config,
            registry,
            policy: Box::new(policy),
            initial_context: initial_context.into(),
            program_label: program_label.into(),
            one_shot_prompt: None,
            redaction_secrets: Vec::new(),
            observer_tee: None,
            build_info: None,
            external_messages: None,
        }
    }

    pub fn with_one_shot_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.one_shot_prompt = Some(prompt.into());
        self
    }

    pub fn with_redaction_secret(mut self, secret: impl Into<String>) -> Self {
        self.redaction_secrets.push(secret.into());
        self
    }

    pub fn with_redaction_secrets<I, S>(mut self, secrets: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.redaction_secrets
            .extend(secrets.into_iter().map(Into::into));
        self
    }

    pub fn with_observer_tee(mut self, tee: impl ObserverTee + 'static) -> Self {
        self.observer_tee = Some(Box::new(tee));
        self
    }

    pub fn with_build_info(mut self, build_info: BuildInfo) -> Self {
        self.build_info = Some(build_info);
        self
    }

    pub fn with_external_messages(
        mut self,
        provider: impl ExternalMessageProvider + 'static,
    ) -> Self {
        self.external_messages = Some(Box::new(provider));
        self
    }
}

#[derive(Debug, Clone)]
pub struct SessionOptions {
    pub stdout_is_tty: bool,
    pub term: Option<String>,
    pub color_probe: ColorProbe,
    pub shutdown: Shutdown,
    pub live_signals: bool,
}

impl SessionOptions {
    pub fn new(shutdown: Shutdown) -> Self {
        Self {
            stdout_is_tty: false,
            term: None,
            color_probe: ColorProbe::Fixed(None),
            shutdown,
            live_signals: false,
        }
    }

    pub fn process(shutdown: Shutdown) -> Self {
        Self {
            stdout_is_tty: theme::stdout_is_tty(),
            term: env::var("TERM").ok(),
            color_probe: ColorProbe::Auto,
            shutdown,
            live_signals: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StreamKind {
    Text,
    Reasoning,
}

struct UiState<W: Write> {
    renderer: Renderer<W>,
    stats: SessionStats,
    step_start: Option<Instant>,
    tool_starts: HashMap<usize, Instant>,
    io_error: Option<String>,
    redactor: Redactor,
    text_stream: StreamRedactor,
    reasoning_stream: StreamRedactor,
    active_stream: Option<StreamKind>,
    tee: Option<Box<dyn ObserverTee>>,
}

impl<W: Write> UiState<W> {
    fn new(
        out: W,
        theme: Theme,
        redactor: Redactor,
        tee: Option<Box<dyn ObserverTee>>,
    ) -> Self {
        let text_stream = redactor.stream();
        let reasoning_stream = redactor.stream();
        Self {
            renderer: Renderer::new(out, theme),
            stats: SessionStats::new(),
            step_start: None,
            tool_starts: HashMap::new(),
            io_error: None,
            redactor,
            text_stream,
            reasoning_stream,
            active_stream: None,
            tee,
        }
    }

    fn record_io(&mut self, result: io::Result<()>) {
        if let Err(error) = result {
            if self.io_error.is_none() {
                self.io_error = Some(error.to_string());
            }
        }
    }

    fn emit_tee(&mut self, event_type: i32, payload: Value) {
        if let Some(tee) = self.tee.as_mut() {
            tee.on_event(event_type, &payload);
        }
    }

    fn push_text(&mut self, delta: &str) {
        if self.active_stream == Some(StreamKind::Reasoning) {
            self.flush_reasoning();
        }
        self.active_stream = Some(StreamKind::Text);
        let safe = self.text_stream.push(delta);
        if safe.is_empty() {
            return;
        }
        let result = self.renderer.agent_response(&safe);
        self.record_io(result);
        self.emit_tee(EVENT_TEXT, json!({"delta": safe}));
    }

    fn push_reasoning(&mut self, delta: &str) {
        if self.active_stream == Some(StreamKind::Text) {
            self.flush_text();
        }
        self.active_stream = Some(StreamKind::Reasoning);
        let safe = self.reasoning_stream.push(delta);
        if safe.is_empty() {
            return;
        }
        let result = self.renderer.thinking(&safe);
        self.record_io(result);
        self.emit_tee(EVENT_REASONING, json!({"delta": safe}));
    }

    fn flush_text(&mut self) {
        let safe = self.text_stream.finish();
        if safe.is_empty() {
            return;
        }
        let result = self.renderer.agent_response(&safe);
        self.record_io(result);
        self.emit_tee(EVENT_TEXT, json!({"delta": safe}));
    }

    fn flush_reasoning(&mut self) {
        let safe = self.reasoning_stream.finish();
        if safe.is_empty() {
            return;
        }
        let result = self.renderer.thinking(&safe);
        self.record_io(result);
        self.emit_tee(EVENT_REASONING, json!({"delta": safe}));
    }

    fn flush_streams(&mut self) {
        self.active_stream = None;
        self.flush_text();
        self.flush_reasoning();
    }

    fn end_section(&mut self) -> io::Result<()> {
        self.flush_streams();
        self.renderer.end_section()
    }

    fn write_summary(&mut self, wall: Duration) -> io::Result<()> {
        self.flush_streams();
        let summary = self
            .redactor
            .redact(&format_session_summary(&self.stats, wall));
        self.renderer.blank_line()?;
        self.renderer.stats(&summary)?;
        self.renderer.end_section()
    }
}

struct UiObserver<W: Write> {
    ui: Rc<RefCell<UiState<W>>>,
}

impl<W: Write> Observer for UiObserver<W> {
    fn on_text_delta(&mut self, delta: &str) {
        self.ui.borrow_mut().push_text(delta);
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.ui.borrow_mut().push_reasoning(delta);
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        let mut ui = self.ui.borrow_mut();
        ui.flush_streams();
        ui.tool_starts.insert(call.index, Instant::now());
        let arguments = parse_tool_display_args(&call.arguments);
        let safe_arguments = ui.redactor.redact_value(&arguments);
        let safe_name = ui.redactor.redact(&call.name);
        let result = ui.renderer.tool_call(&safe_name, &safe_arguments);
        ui.record_io(result);
        let payload = ui.redactor.redact_value(&pending_call_json(call));
        ui.emit_tee(EVENT_TOOL_CALL_STARTED, payload);
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        let mut ui = self.ui.borrow_mut();
        ui.flush_streams();
        let duration = ui
            .tool_starts
            .remove(&call.index)
            .map(|start| start.elapsed())
            .unwrap_or_default();
        let safe_content = ui.redactor.redact(&result.content);
        let result_io = ui.renderer.tool_result(&safe_content);
        ui.record_io(result_io);
        let end_io = ui.renderer.end_section();
        ui.record_io(end_io);
        let step = ui.stats.begin_step();
        let ok = !result.is_error;
        ui.stats.record_tool(&call.name, duration, ok);
        let block = ui
            .redactor
            .redact(&format_tool_step(step, &call.name, duration, ok));
        let stats_io = ui.renderer.stats(&block);
        ui.record_io(stats_io);
        let payload = ui.redactor.redact_value(&tool_finished_json(call, result));
        ui.emit_tee(EVENT_TOOL_CALL_FINISHED, payload);
    }

    fn on_turn_finished(&mut self, metadata: &TurnMetadata) {
        let mut ui = self.ui.borrow_mut();
        ui.flush_streams();
        let duration = ui
            .step_start
            .take()
            .map(|start| start.elapsed())
            .unwrap_or_default();
        let end_io = ui.renderer.end_section();
        ui.record_io(end_io);
        let step = ui.stats.begin_step();
        let block = ui
            .redactor
            .redact(&format_assistant_step(step, duration, metadata));
        ui.stats.record_assistant(metadata);
        let stats_io = ui.renderer.stats(&block);
        ui.record_io(stats_io);
        let payload = ui.redactor.redact_value(&turn_metadata_json(metadata));
        ui.emit_tee(EVENT_TURN_FINISHED, payload);
    }

    fn on_context_pruned(&mut self, pruning: &ContextPruning) {
        let mut ui = self.ui.borrow_mut();
        ui.flush_streams();
        ui.step_start = Some(Instant::now());
        if let Some(block) = format_context_pruning(pruning) {
            let block = ui.redactor.redact(&block);
            let stats_io = ui.renderer.stats(&block);
            ui.record_io(stats_io);
        }
        let payload = json!({
            "omitted_turns": pruning.omitted_turns,
            "omitted_tokens": pruning.omitted_tokens,
        });
        ui.emit_tee(EVENT_CONTEXT_PRUNED, payload);
    }

    fn on_notification(&mut self, event: &SyntheticEvent) {
        let mut ui = self.ui.borrow_mut();
        ui.flush_streams();
        let text = ui.redactor.redact(event.text());
        let completed_at = ui.redactor.redact(&notification_completed_at(event));
        let frame = ui.redactor.redact(&event.frame_json());
        let result = ui.renderer.notification(&text, &completed_at, &frame);
        ui.record_io(result);
    }
}

fn notification_completed_at(event: &SyntheticEvent) -> String {
    let Ok(metadata) = serde_json::from_str::<Value>(event.metadata_json()) else {
        return String::new();
    };
    metadata
        .get("completed_at")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn parse_tool_display_args(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Value::Object(Map::new());
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(value) => value,
        Err(_) => Value::String(raw.to_owned()),
    }
}

fn pending_call_json(call: &PendingToolCall) -> Value {
    json!({
        "index": call.index,
        "id": call.id,
        "name": call.name,
        "arguments": call.arguments,
    })
}

fn tool_finished_json(call: &PendingToolCall, result: &ToolResult) -> Value {
    let mut payload = pending_call_json(call);
    if let Some(object) = payload.as_object_mut() {
        object.insert("content".to_owned(), Value::String(result.content.clone()));
        object.insert("is_error".to_owned(), Value::Bool(result.is_error));
    }
    payload
}

fn usage_json(usage: &UsageMetadata) -> Value {
    json!({
        "prompt_tokens": usage.prompt_tokens,
        "completion_tokens": usage.completion_tokens,
        "total_tokens": usage.total_tokens,
        "cached_tokens": usage.cached_tokens,
        "cache_write_tokens": usage.cache_write_tokens,
        "reasoning_tokens": usage.reasoning_tokens,
        "cost": usage.cost,
    })
}

fn turn_metadata_json(metadata: &TurnMetadata) -> Value {
    json!({
        "http_status": metadata.http_status,
        "log_id": metadata.log_id,
        "response_id": metadata.response_id,
        "model": metadata.model,
        "finish_reason": metadata.finish_reason,
        "usage": usage_json(&metadata.usage),
        "retry_after": metadata.retry_after,
        "retry_after_ms": metadata.retry_after_ms,
    })
}

struct Session<W: Write> {
    agent: Agent,
    ui: Rc<RefCell<UiState<W>>>,
    cancellation: CancellationToken,
    redactor: Redactor,
    external_messages: Option<ExternalMessageHandle>,
    external_paused: bool,
    wake: Option<WakePipe>,
}

impl<W: Write + 'static> Session<W> {
    fn new(
        config: &CommonConfig,
        registry: ToolRegistry,
        policy: Box<dyn ToolPolicy>,
        initial_context: &str,
        out: W,
        theme: Theme,
        redactor: Redactor,
        observer_tee: Option<Box<dyn ObserverTee>>,
        external_messages: Option<Box<dyn ExternalMessageProvider>>,
    ) -> Result<Self, SessionError> {
        let endpoint = EndpointConfig::new(config.base_url.clone(), config.api_token.clone());
        let model = ModelOptions::new(config.model.clone());
        let agent_config = AgentConfig::new(endpoint, model)
            .with_system_prompt(config.system_prompt.clone())
            .with_initial_context(initial_context);
        let budget =
            ContextBudget::new(config.context_window_tokens, config.reserved_output_tokens)
                .with_safety_margin_tokens(config.safety_margin_tokens)
                .with_max_tool_output_bytes(config.max_tool_output_bytes);
        let ui = Rc::new(RefCell::new(UiState::new(
            out,
            theme,
            redactor.clone(),
            observer_tee,
        )));
        let observer = UiObserver {
            ui: Rc::clone(&ui),
        };
        let cancellation = CancellationToken::new();
        let agent = Agent::builder(agent_config, budget)
            .with_registry(registry)
            .with_policy(BoxedPolicy(policy))
            .with_observer(observer)
            .with_cancellation_token(cancellation.clone())
            .with_max_tool_rounds(config.max_tool_rounds)
            .build()
            .map_err(|error| {
                SessionError::new(redactor.redact(&format!("assemble agent: {error}")))
            })?;
        let external_messages = external_messages.map(ExternalMessageHandle::from_boxed);
        Ok(Self {
            agent,
            ui,
            cancellation,
            redactor,
            external_messages,
            external_paused: false,
            wake: None,
        })
    }

    fn cancellation_token(&self) -> &CancellationToken {
        &self.cancellation
    }

    fn io_error(&self) -> Option<String> {
        self.ui.borrow().io_error.clone()
    }

    fn prompt(&mut self, mode: PromptMode) -> io::Result<()> {
        self.ui.borrow_mut().renderer.prompt(mode)
    }

    fn end_section(&mut self) -> io::Result<()> {
        self.ui.borrow_mut().end_section()
    }

    fn record_turn(&mut self) {
        self.ui.borrow_mut().stats.record_turn();
    }

    fn write_summary(&mut self, wall: Duration) -> io::Result<()> {
        self.ui.borrow_mut().write_summary(wall)
    }

    fn run_turn(&mut self, content: impl Into<String>) -> Result<TurnReport, AgentError> {
        self.agent.run_turn(content)
    }

    fn bind_external_wake(&mut self) -> Result<(), String> {
        let Some(provider) = self.external_messages.clone() else {
            return Ok(());
        };
        let pipe = WakePipe::new()
            .map_err(|error| format!("create external message wake pipe: {error}"))?;
        let host_fd = pipe
            .duplicate_write_fd()
            .map_err(|error| format!("duplicate external message wake descriptor: {error}"))?;
        match provider.bind_wake(host_fd) {
            Ok(true) => {
                self.wake = Some(pipe);
                Ok(())
            }
            Ok(false) => {
                unsafe {
                    let _ = libc::close(host_fd);
                }
                Ok(())
            }
            Err(message) => {
                unsafe {
                    let _ = libc::close(host_fd);
                }
                Err(format!("external message wake: {message}"))
            }
        }
    }

    fn wake_read_fd(&self) -> Option<libc::c_int> {
        self.wake.as_ref().map(WakePipe::read_fd)
    }

    fn wake_write_fd(&self) -> Option<libc::c_int> {
        self.wake.as_ref().map(WakePipe::write_fd)
    }

    fn poll_external_message(&mut self) -> IdlePollResult {
        if self.external_paused || self.cancellation.is_cancelled() {
            return IdlePollResult::Continue;
        }
        let result = match self.external_messages.as_ref() {
            Some(provider) => provider.next_message(),
            None => return IdlePollResult::Continue,
        };
        match result {
            Ok(Some(event)) => IdlePollResult::ExternalMessage(Box::new(event)),
            Ok(None) => IdlePollResult::Continue,
            Err(message) => IdlePollResult::Error(format!(
                "external message: {}",
                self.redactor.redact(&message)
            )),
        }
    }

    fn run_external_turn(&mut self, event: SyntheticEvent) -> ExternalTurnResult {
        let original_id = event.id().to_owned();
        let redacted = match redact_synthetic_event(&self.redactor, &event) {
            Ok(event) => event,
            Err(message) => {
                return ExternalTurnResult::Rejected(self.redactor.redact(&message));
            }
        };
        match self.agent.run_synthetic_turn(redacted) {
            Ok(_) => {
                self.record_turn();
                let result = match self.external_messages.as_ref() {
                    Some(provider) => provider.acknowledge(&original_id),
                    None => Ok(()),
                };
                match result {
                    Ok(()) => ExternalTurnResult::Completed,
                    Err(message) => ExternalTurnResult::AcknowledgeFailed(
                        self.redactor.redact(&message),
                    ),
                }
            }
            Err(error) => ExternalTurnResult::Failed(error),
        }
    }

    fn pause_external_polling(&mut self) {
        self.external_paused = true;
    }

    fn resume_external_polling(&mut self) {
        self.external_paused = false;
    }
}

enum ExternalTurnResult {
    Completed,
    Failed(AgentError),
    AcknowledgeFailed(String),
    Rejected(String),
}

fn redact_synthetic_event(
    redactor: &Redactor,
    event: &SyntheticEvent,
) -> Result<SyntheticEvent, String> {
    let metadata: Value = serde_json::from_str(event.metadata_json())
        .map_err(|_| "redact external message metadata: malformed JSON".to_owned())?;
    let safe_metadata = redactor.redact_value(&metadata);
    SyntheticEvent::new(
        redactor.redact(event.id()),
        redactor.redact(event.source()),
        redactor.redact(event.kind()),
        redactor.redact(event.text()),
        safe_metadata,
    )
}

struct PreparedSession {
    config: CommonConfig,
    theme: Theme,
    registry: ToolRegistry,
    policy: Box<dyn ToolPolicy>,
    initial_context: String,
    program_label: String,
    one_shot_prompt: Option<String>,
    redactor: Redactor,
    observer_tee: Option<Box<dyn ObserverTee>>,
    external_messages: Option<Box<dyn ExternalMessageProvider>>,
    options: SessionOptions,
}

fn write_error_line<E: Write>(err: &mut E, redactor: &Redactor, message: &str) {
    let _ = writeln!(err, "{}", redactor.redact(message));
    let _ = err.flush();
}

fn write_failure<E: Write>(err: &mut E, program_label: &str, redactor: &Redactor, message: &str) -> u8 {
    write_error_line(err, redactor, &format!("{program_label}: {message}"));
    1
}

fn prepare_theme<E: Write>(
    config: &CommonConfig,
    options: &SessionOptions,
    err: &mut E,
    program_label: &str,
    redactor: &Redactor,
) -> Result<Theme, u8> {
    if options.stdout_is_tty {
        if let Err(message) =
            theme::check_terminal_colors(options.term.as_deref(), &options.color_probe)
        {
            return Err(write_failure(err, program_label, redactor, &message));
        }
    }
    Theme::from_config(config, options.stdout_is_tty)
        .map_err(|message| write_failure(err, program_label, redactor, &message))
}

fn prepare<E: Write>(
    request: SessionRequest,
    options: SessionOptions,
    err: &mut E,
) -> Result<PreparedSession, u8> {
    let SessionRequest {
        config,
        mut registry,
        policy,
        initial_context,
        program_label,
        one_shot_prompt,
        redaction_secrets,
        observer_tee,
        build_info,
        external_messages,
    } = request;
    let redactor = Redactor::for_session(&config.api_token, &redaction_secrets);
    if program_label.trim().is_empty() {
        write_error_line(err, &redactor, "program label must not be empty");
        return Err(1);
    }
    if let Some(prompt) = &one_shot_prompt {
        if prompt.trim().is_empty() {
            return Err(write_failure(
                err,
                &program_label,
                &redactor,
                "prompt must not be empty",
            ));
        }
    }
    let config = match config.validate() {
        Ok(config) => config,
        Err(error) => {
            return Err(write_failure(
                err,
                &program_label,
                &redactor,
                &error.to_string(),
            ));
        }
    };
    if let Some(build_info) = build_info {
        if let Err(error) = registry.register(BuildInfoTool::new(Some(build_info))) {
            return Err(write_failure(
                err,
                &program_label,
                &redactor,
                &format!("register build_info tool: {error}"),
            ));
        }
    }
    let theme = prepare_theme(&config, &options, err, &program_label, &redactor)?;
    Ok(PreparedSession {
        config,
        theme,
        registry,
        policy,
        initial_context,
        program_label,
        one_shot_prompt,
        redactor,
        observer_tee,
        external_messages,
        options,
    })
}

fn write_shutdown_notice<E: Write>(
    err: &mut E,
    emitted: &mut bool,
    shutdown: &Shutdown,
    program_label: &str,
    redactor: &Redactor,
) {
    if *emitted || shutdown.state() != ShutdownState::ShuttingDown {
        return;
    }
    *emitted = true;
    write_error_line(err, redactor, &shutdown_notice(program_label));
}

enum ReplCommand {
    Exit,
    Clear,
}

fn parse_repl_command(line: &str) -> Option<ReplCommand> {
    match line.trim() {
        "/exit" | "/quit" => Some(ReplCommand::Exit),
        "/clear" => Some(ReplCommand::Clear),
        _ => None,
    }
}

fn continue_after_external_turn<W, E>(
    session: &mut Session<W>,
    event: SyntheticEvent,
    err: &mut E,
    options: &SessionOptions,
    program_label: &str,
    redactor: &Redactor,
    shutdown_notice_emitted: &mut bool,
    exit_code: &mut u8,
) -> bool
where
    W: Write + 'static,
    E: Write,
{
    let result = session.run_external_turn(event);
    let _ = session.end_section();
    match result {
        ExternalTurnResult::Completed => true,
        ExternalTurnResult::Failed(error) => {
            if error.is_cancelled() || options.shutdown.is_shutting_down() {
                if error.is_cancelled() {
                    options.shutdown.request_graceful();
                }
                write_shutdown_notice(
                    err,
                    shutdown_notice_emitted,
                    &options.shutdown,
                    program_label,
                    redactor,
                );
                false
            } else {
                write_error_line(err, redactor, &format!("{program_label}: {error}"));
                session.pause_external_polling();
                true
            }
        }
        ExternalTurnResult::AcknowledgeFailed(message) => {
            write_error_line(
                err,
                redactor,
                &format!("{program_label}: acknowledge external message: {message}"),
            );
            *exit_code = 1;
            false
        }
        ExternalTurnResult::Rejected(message) => {
            write_error_line(
                err,
                redactor,
                &format!("{program_label}: external message: {message}"),
            );
            *exit_code = 1;
            false
        }
    }
}

fn run_repl<R, W, E>(
    session: &mut Session<W>,
    input: &mut R,
    err: &mut E,
    options: &SessionOptions,
    program_label: &str,
    redactor: &Redactor,
    shutdown_notice_emitted: &mut bool,
    session_start: Instant,
) -> u8
where
    R: LineInput + ?Sized,
    W: Write + 'static,
    E: Write,
{
    let cancellation = session.cancellation_token().clone();
    let mut exit_code = 0u8;
    loop {
        if options.shutdown.is_shutting_down() {
            write_shutdown_notice(
                err,
                shutdown_notice_emitted,
                &options.shutdown,
                program_label,
                redactor,
            );
            break;
        }
        match session.poll_external_message() {
            IdlePollResult::Continue => {}
            IdlePollResult::ExternalMessage(event) => {
                if !continue_after_external_turn(
                    session,
                    *event,
                    err,
                    options,
                    program_label,
                    redactor,
                    shutdown_notice_emitted,
                    &mut exit_code,
                ) {
                    break;
                }
                continue;
            }
            IdlePollResult::Error(message) => {
                write_error_line(err, redactor, &format!("{program_label}: {message}"));
                exit_code = 1;
                break;
            }
        }
        if !input.renders_prompt() {
            if let Err(error) = session.prompt(PromptMode::Insert) {
                write_error_line(
                    err,
                    redactor,
                    &format!("{program_label}: write prompt: {error}"),
                );
                exit_code = 1;
                break;
            }
        }
        let wake_fd = session.wake_read_fd();
        let outcome = {
            let mut poll = || {
                if options.shutdown.is_shutting_down() {
                    IdlePollResult::Continue
                } else {
                    session.poll_external_message()
                }
            };
            input.read_line_with_idle(&cancellation, false, &mut poll, wake_fd)
        };
        if !input.renders_prompt() {
            let _ = session.end_section();
        }
        match outcome {
            ReadOutcome::ExternalMessage(event) => {
                if !continue_after_external_turn(
                    session,
                    *event,
                    err,
                    options,
                    program_label,
                    redactor,
                    shutdown_notice_emitted,
                    &mut exit_code,
                ) {
                    break;
                }
                continue;
            }
            ReadOutcome::Line(line) => {
                match parse_repl_command(&line) {
                    Some(ReplCommand::Exit) => {
                        let _ = session.end_section();
                        break;
                    }
                    Some(ReplCommand::Clear) => {
                        if let Err(error) = input.clear_screen() {
                            write_error_line(
                                err,
                                redactor,
                                &format!("{program_label}: clear screen: {error}"),
                            );
                            exit_code = 1;
                            break;
                        }
                        continue;
                    }
                    None => {}
                }
                if line.trim().is_empty() {
                    continue;
                }
                let result = session.run_turn(line);
                let _ = session.end_section();
                match result {
                    Ok(_report) => {
                        session.record_turn();
                        session.resume_external_polling();
                    }
                    Err(error) => {
                        if error.is_cancelled() || options.shutdown.is_shutting_down() {
                            if error.is_cancelled() {
                                options.shutdown.request_graceful();
                            }
                            write_shutdown_notice(
                                err,
                                shutdown_notice_emitted,
                                &options.shutdown,
                                program_label,
                                redactor,
                            );
                            break;
                        }
                        write_error_line(
                            err,
                            redactor,
                            &format!("{program_label}: {error}"),
                        );
                    }
                }
                if let Some(io_error) = session.io_error() {
                    write_error_line(
                        err,
                        redactor,
                        &format!("{program_label}: write output: {io_error}"),
                    );
                    exit_code = 1;
                    break;
                }
            }
            ReadOutcome::Eof => {
                let _ = session.end_section();
                break;
            }
            ReadOutcome::Shutdown => {
                if options.shutdown.is_shutting_down() {
                    write_shutdown_notice(
                        err,
                        shutdown_notice_emitted,
                        &options.shutdown,
                        program_label,
                        redactor,
                    );
                }
                let _ = session.end_section();
                break;
            }
            ReadOutcome::Error(message) => {
                let _ = session.end_section();
                if options.shutdown.is_shutting_down() {
                    write_shutdown_notice(
                        err,
                        shutdown_notice_emitted,
                        &options.shutdown,
                        program_label,
                        redactor,
                    );
                    break;
                }
                write_error_line(err, redactor, &format!("{program_label}: {message}"));
                exit_code = 1;
                break;
            }
        }
    }
    write_shutdown_notice(
        err,
        shutdown_notice_emitted,
        &options.shutdown,
        program_label,
        redactor,
    );
    if options.shutdown.force_exit_requested() {
        let _ = session.end_section();
        return 130;
    }
    let wall = session_start.elapsed();
    if let Err(error) = session.write_summary(wall) {
        if exit_code == 0 {
            write_error_line(
                err,
                redactor,
                &format!("{program_label}: write output: {error}"),
            );
            exit_code = 1;
        }
    }
    if let Some(io_error) = session.io_error() {
        if exit_code == 0 {
            write_error_line(
                err,
                redactor,
                &format!("{program_label}: write output: {io_error}"),
            );
            exit_code = 1;
        }
    }
    exit_code
}

fn run_one_shot<W, E>(
    session: &mut Session<W>,
    prompt: &str,
    err: &mut E,
    options: &SessionOptions,
    program_label: &str,
    redactor: &Redactor,
    shutdown_notice_emitted: &mut bool,
) -> u8
where
    W: Write + 'static,
    E: Write,
{
    let mut exit_code = 0u8;
    if options.shutdown.is_shutting_down() {
        write_shutdown_notice(
            err,
            shutdown_notice_emitted,
            &options.shutdown,
            program_label,
            redactor,
        );
    } else {
        let result = session.run_turn(prompt);
        let _ = session.end_section();
        match result {
            Ok(_report) => {
                session.record_turn();
            }
            Err(error) => {
                if error.is_cancelled() || options.shutdown.is_shutting_down() {
                    if error.is_cancelled() {
                        options.shutdown.request_graceful();
                    }
                    write_shutdown_notice(
                        err,
                        shutdown_notice_emitted,
                        &options.shutdown,
                        program_label,
                        redactor,
                    );
                } else {
                    write_error_line(err, redactor, &format!("{program_label}: {error}"));
                    exit_code = 1;
                }
            }
        }
        if let Some(io_error) = session.io_error() {
            if exit_code == 0 {
                write_error_line(
                    err,
                    redactor,
                    &format!("{program_label}: write output: {io_error}"),
                );
                exit_code = 1;
            }
        }
    }
    write_shutdown_notice(
        err,
        shutdown_notice_emitted,
        &options.shutdown,
        program_label,
        redactor,
    );
    if options.shutdown.force_exit_requested() {
        let _ = session.end_section();
        return 130;
    }
    exit_code
}

fn run_prepared<R, W, E>(prepared: PreparedSession, input: &mut R, out: W, err: &mut E) -> u8
where
    R: LineInput + ?Sized,
    W: Write + 'static,
    E: Write,
{
    let PreparedSession {
        config,
        theme,
        registry,
        policy,
        initial_context,
        program_label,
        one_shot_prompt,
        redactor,
        observer_tee,
        external_messages,
        options,
    } = prepared;
    let session_start = Instant::now();
    if options.shutdown.force_exit_requested() {
        return 130;
    }
    let mut shutdown_notice_emitted = options.shutdown.is_shutting_down();
    let mut session = match Session::new(
        &config,
        registry,
        policy,
        &initial_context,
        out,
        theme,
        redactor.clone(),
        observer_tee,
        external_messages,
    ) {
        Ok(session) => session,
        Err(error) => {
            let _ = writeln!(err, "{}: {}", redactor.redact(&program_label), error.message());
            let _ = err.flush();
            return 1;
        }
    };
    if let Err(message) = session.bind_external_wake() {
        let _ = writeln!(
            err,
            "{}: {}",
            redactor.redact(&program_label),
            redactor.redact(&message)
        );
        let _ = err.flush();
        return 1;
    }
    let cancellation = session.cancellation_token().clone();
    let wake_write_fd = session.wake_write_fd();
    let _monitor = ShutdownMonitor::start(
        options.shutdown.clone(),
        cancellation.clone(),
        options.live_signals,
        wake_write_fd,
    );
    if let Some(prompt) = one_shot_prompt {
        return run_one_shot(
            &mut session,
            &prompt,
            err,
            &options,
            &program_label,
            &redactor,
            &mut shutdown_notice_emitted,
        );
    }
    run_repl(
        &mut session,
        input,
        err,
        &options,
        &program_label,
        &redactor,
        &mut shutdown_notice_emitted,
        session_start,
    )
}

pub fn run_session<R, W, E>(
    request: SessionRequest,
    input: &mut R,
    out: W,
    err: &mut E,
    options: SessionOptions,
) -> u8
where
    R: LineInput + ?Sized,
    W: Write + 'static,
    E: Write,
{
    match prepare(request, options, err) {
        Ok(prepared) => run_prepared(prepared, input, out, err),
        Err(code) => code,
    }
}

pub fn select_input(stdin_is_tty: bool, theme: &Theme, program_label: &str) -> Box<dyn LineInput> {
    if stdin_is_tty {
        Box::new(
            Editor::new(
                Tty::new(libc::STDIN_FILENO, io::stdout()),
                theme.clone(),
            )
            .with_program_label(program_label),
        )
    } else {
        Box::new(StdinInput::new())
    }
}

pub fn run_session_process_io(request: SessionRequest, options: SessionOptions) -> u8 {
    let mut err = io::stderr();
    let prepared = match prepare(request, options, &mut err) {
        Ok(prepared) => prepared,
        Err(code) => return code,
    };
    let mut input: Box<dyn LineInput> = if prepared.one_shot_prompt.is_some() {
        Box::new(StdinInput::new())
    } else {
        let program_label = prepared.redactor.redact(&prepared.program_label);
        select_input(theme::stdin_is_tty(), &prepared.theme, &program_label)
    };
    let out = io::stdout();
    run_prepared(prepared, &mut *input, out, &mut err)
}
