use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fmt;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use framework::{
    Agent, AgentConfig, AgentError, CancellationToken, ContextBudget, ContextPruning,
    EndpointConfig, ModelOptions, Observer, PendingToolCall, Tool, ToolDecision, ToolPolicy,
    ToolRegistry, ToolResult, TurnMetadata, TurnReport, empty_parameters, require_object,
};
use python_eval::PythonEvalTool;
use serde_json::{Map, Value, json};

use harness_cli_core::config::{self, Config};
use harness_cli_core::editor::{Editor, Tty};
use harness_cli_core::input::{LineInput, ReadOutcome, StdinInput};
use harness_cli_core::render::{PromptMode, Renderer};
use harness_cli_core::signal::{Shutdown, ShutdownMonitor};
use harness_cli_core::stats::{
    SessionStats, format_assistant_step, format_context_pruning, format_session_summary,
    format_tool_step,
};
use harness_cli_core::theme::{self, ColorProbe, Theme};
use harness_cli_core::{COMMIT, VERSION};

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

struct BuildInfoTool;

impl Tool for BuildInfoTool {
    fn name(&self) -> &str {
        "build_info"
    }

    fn description(&self) -> &str {
        "Return the harness-cli build version and commit SHA."
    }

    fn parameters(&self) -> Value {
        empty_parameters()
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        if let Err(result) = require_object(self.name(), arguments) {
            return result;
        }
        let output = json!({
            "version": VERSION,
            "commit": COMMIT,
        })
        .to_string();
        ToolResult::success(output)
    }

    fn parallel_safe(&self) -> bool {
        false
    }
}

struct AllowAll;

impl ToolPolicy for AllowAll {
    fn decide(&mut self, _call: &PendingToolCall) -> ToolDecision {
        ToolDecision::Allow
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

pub struct Session<W: Write> {
    agent: Agent,
    ui: Rc<RefCell<UiState<W>>>,
    cancellation: CancellationToken,
}

impl<W: Write + 'static> Session<W> {
    pub fn new(config: &Config, out: W, theme: Theme) -> Result<Self, SessionError> {
        let endpoint = EndpointConfig::new(config.base_url.clone(), config.api_token.clone());
        let model = ModelOptions::new(config.model.clone());
        let agent_config =
            AgentConfig::new(endpoint, model).with_system_prompt(config.system_prompt.clone());
        let budget =
            ContextBudget::new(config.context_window_tokens, config.reserved_output_tokens)
                .with_safety_margin_tokens(config.safety_margin_tokens)
                .with_max_tool_output_bytes(config.max_tool_output_bytes);
        let mut registry = ToolRegistry::new();
        let python = PythonEvalTool::new(config.python_eval_config())
            .map_err(|error| SessionError::new(format!("python_eval tool: {error}")))?;
        registry
            .register(python)
            .map_err(|error| SessionError::new(format!("register python_eval: {error}")))?;
        registry
            .register(BuildInfoTool)
            .map_err(|error| SessionError::new(format!("register build_info: {error}")))?;
        let ui = Rc::new(RefCell::new(UiState::new(out, theme)));
        let observer = UiObserver {
            ui: Rc::clone(&ui),
        };
        let cancellation = CancellationToken::new();
        let agent = Agent::builder(agent_config, budget)
            .with_registry(registry)
            .with_policy(AllowAll)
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

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    pub fn agent_mut(&mut self) -> &mut Agent {
        &mut self.agent
    }

    pub fn cancellation_token(&self) -> &CancellationToken {
        &self.cancellation
    }

    pub fn stats(&self) -> SessionStats {
        self.ui.borrow().stats.clone()
    }

    pub fn io_error(&self) -> Option<String> {
        self.ui.borrow().io_error.clone()
    }

    pub fn prompt(&mut self, mode: PromptMode) -> io::Result<()> {
        self.ui.borrow_mut().renderer.prompt(mode)
    }

    pub fn end_section(&mut self) -> io::Result<()> {
        self.ui.borrow_mut().renderer.end_section()
    }

    pub fn record_turn(&mut self) {
        self.ui.borrow_mut().stats.record_turn();
    }

    pub fn write_summary(&mut self, wall: Duration) -> io::Result<()> {
        self.ui.borrow_mut().write_summary(wall)
    }

    pub fn run_turn(&mut self, content: impl Into<String>) -> Result<TurnReport, AgentError> {
        self.agent.run_turn(content)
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
}

fn write_failure<E: Write>(err: &mut E, message: &str) -> u8 {
    let _ = writeln!(err, "harness-cli: {message}");
    let _ = err.flush();
    1
}

pub fn run_session<R: LineInput + ?Sized, W: Write + 'static, E: Write>(
    config: Config,
    input: &mut R,
    out: W,
    err: &mut E,
    options: SessionOptions,
) -> u8 {
    let config = match config.validate() {
        Ok(config) => config,
        Err(error) => return write_failure(err, &error.to_string()),
    };
    if options.stdout_is_tty {
        if let Err(message) =
            theme::check_terminal_colors(options.term.as_deref(), &options.color_probe)
        {
            return write_failure(err, &message);
        }
    }
    let theme = match Theme::from_config(&config, options.stdout_is_tty) {
        Ok(theme) => theme,
        Err(message) => return write_failure(err, &message),
    };
    run_session_with_theme(config, theme, input, out, err, options)
}

fn run_session_with_theme<R: LineInput + ?Sized, W: Write + 'static, E: Write>(
    config: Config,
    theme: Theme,
    input: &mut R,
    out: W,
    err: &mut E,
    options: SessionOptions,
) -> u8 {
    let session_start = Instant::now();
    if options.shutdown.force_exit_requested() {
        return 130;
    }
    let mut session = match Session::new(&config, out, theme) {
        Ok(session) => session,
        Err(error) => return write_failure(err, &error.to_string()),
    };
    let cancellation = session.cancellation_token().clone();
    let _monitor = ShutdownMonitor::start(
        options.shutdown.clone(),
        cancellation.clone(),
        options.live_signals,
    );
    let mut exit_code = 0u8;
    loop {
        if options.shutdown.is_shutting_down() {
            break;
        }
        if !input.renders_prompt() {
            if let Err(error) = session.prompt(PromptMode::Insert) {
                let _ = writeln!(err, "harness-cli: write prompt: {error}");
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
                if line.trim().is_empty() {
                    continue;
                }
                let result = session.agent_mut().run_turn(line);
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
                            break;
                        }
                        let _ = writeln!(err, "harness-cli: {error}");
                        let _ = err.flush();
                    }
                }
                if let Some(io_error) = session.io_error() {
                    let _ = writeln!(err, "harness-cli: write output: {io_error}");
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
                options.shutdown.request_graceful();
                let _ = session.end_section();
                break;
            }
            ReadOutcome::Error(message) => {
                let _ = session.end_section();
                if options.shutdown.is_shutting_down() {
                    break;
                }
                let _ = writeln!(err, "harness-cli: {message}");
                let _ = err.flush();
                exit_code = 1;
                break;
            }
        }
    }
    if options.shutdown.force_exit_requested() {
        let _ = session.end_section();
        return 130;
    }
    let wall = session_start.elapsed();
    if let Err(error) = session.write_summary(wall) {
        if exit_code == 0 {
            let _ = writeln!(err, "harness-cli: write output: {error}");
            let _ = err.flush();
            exit_code = 1;
        }
    }
    if let Some(io_error) = session.io_error() {
        if exit_code == 0 {
            let _ = writeln!(err, "harness-cli: write output: {io_error}");
            let _ = err.flush();
            exit_code = 1;
        }
    }
    exit_code
}

pub fn run_cli(config_path: Option<&Path>) -> u8 {
    let shutdown = match Shutdown::install() {
        Ok(shutdown) => shutdown,
        Err(error) => {
            let mut err = io::stderr();
            return write_failure(&mut err, &format!("install signal handlers: {error}"));
        }
    };
    let path = match config_path {
        Some(path) => path.to_path_buf(),
        None => match config::config_path() {
            Ok(path) => path,
            Err(error) => {
                let mut err = io::stderr();
                return write_failure(&mut err, error.message());
            }
        },
    };
    let mut err = io::stderr();
    let config_result = {
        let mut read_line = |secret: bool| config::read_line_from_stdin(secret);
        config::load_or_bootstrap_with(&path, &mut err, &mut read_line)
    };
    let config = match config_result {
        Ok(config) => config,
        Err(error) => return write_failure(&mut err, error.message()),
    };
    let stdout_is_tty = theme::stdout_is_tty();
    let stdin_is_tty = theme::stdin_is_tty();
    let term = env::var("TERM").ok();
    if stdout_is_tty {
        if let Err(message) = theme::check_terminal_colors(term.as_deref(), &ColorProbe::Auto) {
            return write_failure(&mut err, &message);
        }
    }
    let theme = match Theme::from_config(&config, stdout_is_tty) {
        Ok(theme) => theme,
        Err(message) => return write_failure(&mut err, &message),
    };
    let mut input: Box<dyn LineInput> = if stdin_is_tty {
        Box::new(Editor::new(
            Tty::new(libc::STDIN_FILENO, io::stdout()),
            theme.clone(),
        ))
    } else {
        Box::new(StdinInput::new())
    };
    let options = SessionOptions {
        stdout_is_tty,
        term,
        color_probe: ColorProbe::Auto,
        shutdown,
        live_signals: true,
    };
    let out = io::stdout();
    run_session_with_theme(config, theme, &mut *input, out, &mut err, options)
}
