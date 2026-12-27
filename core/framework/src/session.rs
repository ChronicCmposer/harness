use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fmt;
use std::io::{self, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use framework::{
    Agent, AgentConfig, AgentError, ContextBudget, ContextPruning, EndpointConfig, ModelOptions,
    Observer, PendingToolCall, ToolDecision, ToolPolicy, ToolRegistry, ToolResult, TurnMetadata,
    TurnReport,
};
use framework_core::{CancellationToken, CommonConfig};
use serde_json::{Map, Value};

use crate::editor::{Editor, Tty};
use crate::input::{LineInput, ReadOutcome, StdinInput};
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

pub struct SessionRequest {
    pub config: CommonConfig,
    pub registry: ToolRegistry,
    pub policy: Box<dyn ToolPolicy>,
    pub initial_context: String,
    pub program_label: String,
    pub one_shot_prompt: Option<String>,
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
        }
    }

    pub fn with_one_shot_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.one_shot_prompt = Some(prompt.into());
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

struct UiState<W: Write> {
    renderer: Renderer<W>,
    stats: SessionStats,
    step_start: Option<Instant>,
    tool_starts: HashMap<usize, Instant>,
    io_error: Option<String>,
}

impl<W: Write> UiState<W> {
    fn new(out: W, theme: Theme) -> Self {
        Self {
            renderer: Renderer::new(out, theme),
            stats: SessionStats::new(),
            step_start: None,
            tool_starts: HashMap::new(),
            io_error: None,
        }
    }

    fn record_io(&mut self, result: io::Result<()>) {
        if let Err(error) = result {
            if self.io_error.is_none() {
                self.io_error = Some(error.to_string());
            }
        }
    }

    fn write_summary(&mut self, wall: Duration) -> io::Result<()> {
        let summary = format_session_summary(&self.stats, wall);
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
        let mut ui = self.ui.borrow_mut();
        let result = ui.renderer.agent_response(delta);
        ui.record_io(result);
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        let mut ui = self.ui.borrow_mut();
        let result = ui.renderer.thinking(delta);
        ui.record_io(result);
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        let mut ui = self.ui.borrow_mut();
        ui.tool_starts.insert(call.index, Instant::now());
        let arguments = parse_tool_display_args(&call.arguments);
        let result = ui.renderer.tool_call(&call.name, &arguments);
        ui.record_io(result);
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        let mut ui = self.ui.borrow_mut();
        let duration = ui
            .tool_starts
            .remove(&call.index)
            .map(|start| start.elapsed())
            .unwrap_or_default();
        let result_io = ui.renderer.tool_result(&result.content);
        ui.record_io(result_io);
        let end_io = ui.renderer.end_section();
        ui.record_io(end_io);
        let step = ui.stats.begin_step();
        let ok = !result.is_error;
        ui.stats.record_tool(&call.name, duration, ok);
        let block = format_tool_step(step, &call.name, duration, ok);
        let stats_io = ui.renderer.stats(&block);
        ui.record_io(stats_io);
    }

    fn on_turn_finished(&mut self, metadata: &TurnMetadata) {
        let mut ui = self.ui.borrow_mut();
        let duration = ui
            .step_start
            .take()
            .map(|start| start.elapsed())
            .unwrap_or_default();
        let end_io = ui.renderer.end_section();
        ui.record_io(end_io);
        let step = ui.stats.begin_step();
        let block = format_assistant_step(step, duration, metadata);
        ui.stats.record_assistant(metadata);
        let stats_io = ui.renderer.stats(&block);
        ui.record_io(stats_io);
    }

    fn on_context_pruned(&mut self, pruning: &ContextPruning) {
        let mut ui = self.ui.borrow_mut();
        ui.step_start = Some(Instant::now());
        if let Some(block) = format_context_pruning(pruning) {
            let stats_io = ui.renderer.stats(&block);
            ui.record_io(stats_io);
        }
    }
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

struct Session<W: Write> {
    agent: Agent,
    ui: Rc<RefCell<UiState<W>>>,
    cancellation: CancellationToken,
}

impl<W: Write + 'static> Session<W> {
    fn new(
        config: &CommonConfig,
        registry: ToolRegistry,
        policy: Box<dyn ToolPolicy>,
        initial_context: &str,
        out: W,
        theme: Theme,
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
        let ui = Rc::new(RefCell::new(UiState::new(out, theme)));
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
            .map_err(|error| SessionError::new(format!("assemble agent: {error}")))?;
        Ok(Self {
            agent,
            ui,
            cancellation,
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
        self.ui.borrow_mut().renderer.end_section()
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
}

struct PreparedSession {
    config: CommonConfig,
    theme: Theme,
    registry: ToolRegistry,
    policy: Box<dyn ToolPolicy>,
    initial_context: String,
    program_label: String,
    one_shot_prompt: Option<String>,
    options: SessionOptions,
}

fn write_failure<E: Write>(err: &mut E, program_label: &str, message: &str) -> u8 {
    let _ = writeln!(err, "{program_label}: {message}");
    let _ = err.flush();
    1
}

fn prepare_theme<E: Write>(
    config: &CommonConfig,
    options: &SessionOptions,
    err: &mut E,
    program_label: &str,
) -> Result<Theme, u8> {
    if options.stdout_is_tty {
        if let Err(message) =
            theme::check_terminal_colors(options.term.as_deref(), &options.color_probe)
        {
            return Err(write_failure(err, program_label, &message));
        }
    }
    Theme::from_config(config, options.stdout_is_tty)
        .map_err(|message| write_failure(err, program_label, &message))
}

fn prepare<E: Write>(
    request: SessionRequest,
    options: SessionOptions,
    err: &mut E,
) -> Result<PreparedSession, u8> {
    let SessionRequest {
        config,
        registry,
        policy,
        initial_context,
        program_label,
        one_shot_prompt,
    } = request;
    if program_label.trim().is_empty() {
        let _ = writeln!(err, "program label must not be empty");
        let _ = err.flush();
        return Err(1);
    }
    if let Some(prompt) = &one_shot_prompt {
        if prompt.trim().is_empty() {
            return Err(write_failure(err, &program_label, "prompt must not be empty"));
        }
    }
    let config = match config.validate() {
        Ok(config) => config,
        Err(error) => return Err(write_failure(err, &program_label, &error.to_string())),
    };
    let theme = prepare_theme(&config, &options, err, &program_label)?;
    Ok(PreparedSession {
        config,
        theme,
        registry,
        policy,
        initial_context,
        program_label,
        one_shot_prompt,
        options,
    })
}

fn write_shutdown_notice<E: Write>(
    err: &mut E,
    emitted: &mut bool,
    shutdown: &Shutdown,
    program_label: &str,
) {
    if *emitted || shutdown.state() != ShutdownState::ShuttingDown {
        return;
    }
    *emitted = true;
    let _ = writeln!(err, "{}", shutdown_notice(program_label));
    let _ = err.flush();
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

fn run_repl<R, W, E>(
    session: &mut Session<W>,
    input: &mut R,
    err: &mut E,
    options: &SessionOptions,
    program_label: &str,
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
            write_shutdown_notice(err, shutdown_notice_emitted, &options.shutdown, program_label);
            break;
        }
        if !input.renders_prompt() {
            if let Err(error) = session.prompt(PromptMode::Insert) {
                let _ = writeln!(err, "{program_label}: write prompt: {error}");
                let _ = err.flush();
                exit_code = 1;
                break;
            }
        }
        let outcome = input.read_line(&cancellation, false);
        if !input.renders_prompt() {
            let _ = session.end_section();
        }
        match outcome {
            ReadOutcome::Line(line) => {
                match parse_repl_command(&line) {
                    Some(ReplCommand::Exit) => {
                        let _ = session.end_section();
                        break;
                    }
                    Some(ReplCommand::Clear) => {
                        if let Err(error) = input.clear_screen() {
                            let _ = writeln!(err, "{program_label}: clear screen: {error}");
                            let _ = err.flush();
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
                            );
                            break;
                        }
                        let _ = writeln!(err, "{program_label}: {error}");
                        let _ = err.flush();
                    }
                }
                if let Some(io_error) = session.io_error() {
                    let _ = writeln!(err, "{program_label}: write output: {io_error}");
                    let _ = err.flush();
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
                    );
                    break;
                }
                let _ = writeln!(err, "{program_label}: {message}");
                let _ = err.flush();
                exit_code = 1;
                break;
            }
        }
    }
    write_shutdown_notice(err, shutdown_notice_emitted, &options.shutdown, program_label);
    if options.shutdown.force_exit_requested() {
        let _ = session.end_section();
        return 130;
    }
    let wall = session_start.elapsed();
    if let Err(error) = session.write_summary(wall) {
        if exit_code == 0 {
            let _ = writeln!(err, "{program_label}: write output: {error}");
            let _ = err.flush();
            exit_code = 1;
        }
    }
    if let Some(io_error) = session.io_error() {
        if exit_code == 0 {
            let _ = writeln!(err, "{program_label}: write output: {io_error}");
            let _ = err.flush();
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
    shutdown_notice_emitted: &mut bool,
) -> u8
where
    W: Write + 'static,
    E: Write,
{
    let mut exit_code = 0u8;
    if options.shutdown.is_shutting_down() {
        write_shutdown_notice(err, shutdown_notice_emitted, &options.shutdown, program_label);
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
                    );
                } else {
                    let _ = writeln!(err, "{program_label}: {error}");
                    let _ = err.flush();
                    exit_code = 1;
                }
            }
        }
        if let Some(io_error) = session.io_error() {
            if exit_code == 0 {
                let _ = writeln!(err, "{program_label}: write output: {io_error}");
                let _ = err.flush();
                exit_code = 1;
            }
        }
    }
    write_shutdown_notice(err, shutdown_notice_emitted, &options.shutdown, program_label);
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
        options,
    } = prepared;
    let session_start = Instant::now();
    if options.shutdown.force_exit_requested() {
        return 130;
    }
    let mut shutdown_notice_emitted = options.shutdown.is_shutting_down();
    let mut session =
        match Session::new(&config, registry, policy, &initial_context, out, theme) {
            Ok(session) => session,
            Err(error) => return write_failure(err, &program_label, &error.to_string()),
        };
    let cancellation = session.cancellation_token().clone();
    let _monitor = ShutdownMonitor::start(
        options.shutdown.clone(),
        cancellation.clone(),
        options.live_signals,
    );
    if let Some(prompt) = one_shot_prompt {
        return run_one_shot(
            &mut session,
            &prompt,
            err,
            &options,
            &program_label,
            &mut shutdown_notice_emitted,
        );
    }
    run_repl(
        &mut session,
        input,
        err,
        &options,
        &program_label,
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
        select_input(
            theme::stdin_is_tty(),
            &prepared.theme,
            &prepared.program_label,
        )
    };
    let out = io::stdout();
    run_prepared(prepared, &mut *input, out, &mut err)
}
