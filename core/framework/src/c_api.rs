use std::collections::HashSet;
use std::env;
use std::ffi::{CStr, CString};
use std::io::{self, Write};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr;

use framework::config_file::{
    CommonConfig, config_path_with_override, load_from_path, load_or_bootstrap_common_from_env,
};
use framework::{
    Agent, AgentConfig, AgentError, BuildInfo, BuildInfoTool, CancellationToken, ContextBudget,
    ContextPruning, EndpointConfig, MAX_SYNTHETIC_EVENT_FRAME_BYTES, ModelOptions, Observer,
    PendingToolCall, SyntheticEvent, Tool, ToolDecision, ToolPolicy, ToolRegistry, ToolResult,
    TurnMetadata, TurnReport, UsageMetadata, empty_parameters, redact_secret,
    validate_initial_context,
};
use framework_session::input::{LineInput, ReadOutcome};
use framework_session::redaction::Redactor;
use framework_session::session::{
    ExternalMessageProvider, ObserverTee, SessionOptions, SessionRequest, run_session,
    run_session_process_io,
};
use framework_session::signal::{Shutdown, SignalHandlerRestore};
use framework_session::theme::{self, ColorProbe, Theme};
use serde_json::{Value, json};

pub const LIBHARNESS_STATUS_OK: c_int = 0;
pub const LIBHARNESS_STATUS_INVALID_ARGUMENT: c_int = 1;
pub const LIBHARNESS_STATUS_CONFIG: c_int = 2;
pub const LIBHARNESS_STATUS_RUNTIME: c_int = 3;
pub const LIBHARNESS_STATUS_PANIC: c_int = 4;

pub const LIBHARNESS_EVENT_TEXT: c_int = 0;
pub const LIBHARNESS_EVENT_REASONING: c_int = 1;
pub const LIBHARNESS_EVENT_TOOL_CALL_STARTED: c_int = 2;
pub const LIBHARNESS_EVENT_TOOL_CALL_FINISHED: c_int = 3;
pub const LIBHARNESS_EVENT_TURN_FINISHED: c_int = 4;
pub const LIBHARNESS_EVENT_CONTEXT_PRUNED: c_int = 5;

pub const LIBHARNESS_READ_LINE: c_int = 0;
pub const LIBHARNESS_READ_EOF: c_int = 1;
pub const LIBHARNESS_READ_SHUTDOWN: c_int = 2;
pub const LIBHARNESS_READ_ERROR: c_int = 3;

pub const LIBHARNESS_STREAM_STDOUT: c_int = 0;
pub const LIBHARNESS_STREAM_STDERR: c_int = 1;

const INTERNAL_ERROR_JSON: &str =
    "{\"error\":{\"code\":\"panic\",\"message\":\"internal error\",\"status\":4}}";

pub mod build_info {
    include!(env!("LIBHARNESS_BUILD_INFO_RS"));
}

pub type ToolExecutorCallback = Option<
    unsafe extern "C-unwind" fn(
        user_data: *mut c_void,
        tool_name: *const c_char,
        arguments_json: *const c_char,
        out_is_error: *mut c_int,
    ) -> *const c_char,
>;

pub type ObserverCallback = Option<
    unsafe extern "C-unwind" fn(
        user_data: *mut c_void,
        event_type: c_int,
        payload_json: *const c_char,
    ),
>;

pub type PolicyCallback = Option<
    unsafe extern "C-unwind" fn(
        user_data: *mut c_void,
        tool_call_json: *const c_char,
        out_deny_reason: *mut *const c_char,
    ) -> c_int,
>;

pub type LineReadCallback = Option<
    unsafe extern "C-unwind" fn(user_data: *mut c_void, out_text: *mut *const c_char) -> c_int,
>;

pub type OutputWriteCallback = Option<
    unsafe extern "C-unwind" fn(
        user_data: *mut c_void,
        stream: c_int,
        bytes: *const c_char,
        length: usize,
    ) -> c_int,
>;

pub type IsTtyCallback = Option<unsafe extern "C-unwind" fn(user_data: *mut c_void) -> c_int>;

pub type ClearScreenCallback = Option<unsafe extern "C-unwind" fn(user_data: *mut c_void) -> c_int>;

pub type ExternalMessageNextCallback = Option<
    unsafe extern "C-unwind" fn(user_data: *mut c_void) -> *const c_char,
>;

pub type ExternalMessageAckCallback = Option<
    unsafe extern "C-unwind" fn(user_data: *mut c_void, message_id: *const c_char) -> c_int,
>;

pub type ExternalMessageWakeCallback = Option<
    unsafe extern "C-unwind" fn(user_data: *mut c_void, wake_fd: c_int),
>;

#[repr(C)]
pub struct LibharnessSessionIo {
    pub read_line: LineReadCallback,
    pub write_output: OutputWriteCallback,
    pub is_tty: IsTtyCallback,
    pub clear_screen: ClearScreenCallback,
}

#[repr(C)]
pub struct LibharnessAgentOptions {
    pub config_json: *const c_char,
    pub tools_json: *const c_char,
    pub tool_executor: ToolExecutorCallback,
    pub observer: ObserverCallback,
    pub policy: PolicyCallback,
    pub user_data: *mut c_void,
    pub initial_context: *const c_char,
}

#[repr(C)]
pub struct LibharnessSessionOptions {
    pub config_json: *const c_char,
    pub tools_json: *const c_char,
    pub tool_executor: ToolExecutorCallback,
    pub observer_tee: ObserverCallback,
    pub policy: PolicyCallback,
    pub user_data: *mut c_void,
    pub initial_context: *const c_char,
    pub program_label: *const c_char,
    pub one_shot_prompt: *const c_char,
    pub redaction_secrets_json: *const c_char,
    pub io: *const LibharnessSessionIo,
    pub build_info_json: *const c_char,
    pub config_path: *const c_char,
    pub external_message_next: ExternalMessageNextCallback,
    pub external_message_ack: ExternalMessageAckCallback,
    pub external_message_wake: ExternalMessageWakeCallback,
}

pub struct LibharnessAgent {
    agent: Agent,
    secret: String,
}

struct ParsedTool {
    name: String,
    description: String,
    parameters: Value,
}

struct CallbackTool {
    name: String,
    description: String,
    parameters: Value,
    executor: ToolExecutorCallback,
    user_data: *mut c_void,
}

unsafe impl Send for CallbackTool {}

unsafe impl Sync for CallbackTool {}

impl Tool for CallbackTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn parameters(&self) -> Value {
        self.parameters.clone()
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        let Some(executor) = self.executor else {
            return ToolResult::error(format!("{}: tool executor is not configured", self.name));
        };
        let Ok(name_c) = CString::new(self.name.as_str()) else {
            return ToolResult::error(format!("{}: tool name is invalid", self.name));
        };
        let arguments_text = match serde_json::to_string(arguments) {
            Ok(text) => text,
            Err(error) => {
                return ToolResult::error(format!("{}: encode arguments: {error}", self.name));
            }
        };
        let Ok(arguments_c) = CString::new(arguments_text) else {
            return ToolResult::error(format!("{}: arguments are invalid", self.name));
        };
        let mut is_error: c_int = 0;
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            executor(
                self.user_data,
                name_c.as_ptr(),
                arguments_c.as_ptr(),
                &mut is_error,
            )
        }));
        let raw = match outcome {
            Ok(raw) => raw,
            Err(_) => return ToolResult::error(format!("{}: tool executor panicked", self.name)),
        };
        if raw.is_null() {
            return ToolResult::error(format!("{}: tool executor returned null", self.name));
        }
        let content = match unsafe { CStr::from_ptr(raw) }.to_str() {
            Ok(text) => text.to_owned(),
            Err(_) => {
                return ToolResult::error(format!(
                    "{}: tool executor returned non-UTF-8 content",
                    self.name
                ));
            }
        };
        if is_error != 0 {
            ToolResult::error(content)
        } else {
            ToolResult::success(content)
        }
    }
}

struct CallbackPolicy {
    callback: PolicyCallback,
    user_data: *mut c_void,
}

impl CallbackPolicy {
    fn new(callback: PolicyCallback, user_data: *mut c_void) -> Self {
        Self {
            callback,
            user_data,
        }
    }
}

impl ToolPolicy for CallbackPolicy {
    fn decide(&mut self, call: &PendingToolCall) -> ToolDecision {
        let Some(callback) = self.callback else {
            return ToolDecision::Allow;
        };
        let Ok(call_c) = CString::new(pending_call_json(call).to_string()) else {
            return ToolDecision::deny("policy callback input is invalid");
        };
        let mut deny_reason: *const c_char = ptr::null();
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            callback(self.user_data, call_c.as_ptr(), &mut deny_reason)
        }));
        match outcome {
            Ok(0) => ToolDecision::Allow,
            Ok(_) => ToolDecision::deny(read_deny_reason(deny_reason)),
            Err(_) => ToolDecision::deny("policy callback panicked"),
        }
    }
}

struct CallbackObserver {
    callback: ObserverCallback,
    user_data: *mut c_void,
}

impl CallbackObserver {
    fn new(callback: ObserverCallback, user_data: *mut c_void) -> Self {
        Self {
            callback,
            user_data,
        }
    }

    fn emit(&self, event_type: c_int, payload: Value) {
        let Some(callback) = self.callback else {
            return;
        };
        let Ok(payload_c) = CString::new(payload.to_string()) else {
            return;
        };
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            callback(self.user_data, event_type, payload_c.as_ptr());
        }));
    }
}

impl Observer for CallbackObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.emit(LIBHARNESS_EVENT_TEXT, json!({"delta": delta}));
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.emit(LIBHARNESS_EVENT_REASONING, json!({"delta": delta}));
    }

    fn on_tool_call_started(&mut self, call: &PendingToolCall) {
        self.emit(LIBHARNESS_EVENT_TOOL_CALL_STARTED, pending_call_json(call));
    }

    fn on_tool_call_finished(&mut self, call: &PendingToolCall, result: &ToolResult) {
        let mut payload = pending_call_json(call);
        if let Some(object) = payload.as_object_mut() {
            object.insert("content".to_owned(), Value::String(result.content.clone()));
            object.insert("is_error".to_owned(), Value::Bool(result.is_error));
        }
        self.emit(LIBHARNESS_EVENT_TOOL_CALL_FINISHED, payload);
    }

    fn on_turn_finished(&mut self, metadata: &TurnMetadata) {
        self.emit(LIBHARNESS_EVENT_TURN_FINISHED, turn_metadata_json(metadata));
    }

    fn on_context_pruned(&mut self, pruning: &ContextPruning) {
        self.emit(
            LIBHARNESS_EVENT_CONTEXT_PRUNED,
            json!({
                "omitted_turns": pruning.omitted_turns,
                "omitted_tokens": pruning.omitted_tokens,
            }),
        );
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_agent_new(
    options: *const LibharnessAgentOptions,
    out_agent: *mut *mut LibharnessAgent,
    out_error_json: *mut *mut c_char,
) -> c_int {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        create_agent_ffi(options, out_agent, out_error_json)
    }));
    match outcome {
        Ok(status) => status,
        Err(_) => {
            if !out_agent.is_null() {
                unsafe { *out_agent = ptr::null_mut() };
            }
            write_error_json(out_error_json, LIBHARNESS_STATUS_PANIC, "internal panic");
            LIBHARNESS_STATUS_PANIC
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_agent_run_turn(
    agent: *mut LibharnessAgent,
    user_content: *const c_char,
    out_report_json: *mut *mut c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        run_turn_ffi(agent, user_content, out_report_json, out_error_json)
    }));
    match outcome {
        Ok(status) => status,
        Err(_) => {
            if !out_report_json.is_null() {
                unsafe { *out_report_json = ptr::null_mut() };
            }
            write_error_json(out_error_json, LIBHARNESS_STATUS_PANIC, "internal panic");
            LIBHARNESS_STATUS_PANIC
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_session_run(
    options: *const LibharnessSessionOptions,
    out_exit_code: *mut c_int,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_exit_code.is_null() {
        unsafe { *out_exit_code = 0 };
    }
    if !out_error_json.is_null() {
        unsafe { *out_error_json = ptr::null_mut() };
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        run_session_ffi(options, out_exit_code, out_error_json)
    }));
    match outcome {
        Ok(status) => status,
        Err(_) => {
            if !out_exit_code.is_null() {
                unsafe { *out_exit_code = 0 };
            }
            write_error_json(out_error_json, LIBHARNESS_STATUS_PANIC, "internal panic");
            LIBHARNESS_STATUS_PANIC
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_config_load(
    app_dir: *const c_char,
    config_path: *const c_char,
    bootstrap: c_int,
    out_config_json: *mut *mut c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        config_load_ffi(
            app_dir,
            config_path,
            bootstrap,
            out_config_json,
            out_error_json,
        )
    }));
    match outcome {
        Ok(status) => status,
        Err(_) => {
            if !out_config_json.is_null() {
                unsafe { *out_config_json = ptr::null_mut() };
            }
            write_error_json(out_error_json, LIBHARNESS_STATUS_PANIC, "internal panic");
            LIBHARNESS_STATUS_PANIC
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_config_resolve_path(
    app_dir: *const c_char,
    config_path: *const c_char,
    out_path: *mut *mut c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        config_resolve_path_ffi(app_dir, config_path, out_path, out_error_json)
    }));
    match outcome {
        Ok(status) => status,
        Err(_) => {
            if !out_path.is_null() {
                unsafe { *out_path = ptr::null_mut() };
            }
            write_error_json(out_error_json, LIBHARNESS_STATUS_PANIC, "internal panic");
            LIBHARNESS_STATUS_PANIC
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn libharness_build_info() -> *mut c_char {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        into_c_string(
            json!({
                "version": build_info::VERSION,
                "commit": build_info::COMMIT,
            })
            .to_string(),
        )
    }));
    match outcome {
        Ok(pointer) => pointer,
        Err(_) => new_internal_error_string(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_agent_free(agent: *mut LibharnessAgent) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !agent.is_null() {
            unsafe { drop(Box::from_raw(agent)) };
        }
    }));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn libharness_string_free(text: *mut c_char) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !text.is_null() {
            unsafe { drop(CString::from_raw(text)) };
        }
    }));
}

fn config_load_ffi(
    app_dir: *const c_char,
    config_path: *const c_char,
    bootstrap: c_int,
    out_config_json: *mut *mut c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_config_json.is_null() {
        unsafe { *out_config_json = ptr::null_mut() };
    }
    if !out_error_json.is_null() {
        unsafe { *out_error_json = ptr::null_mut() };
    }
    if out_config_json.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "out_config_json must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let app_dir_text = match required_utf8(app_dir, "app_dir") {
        Ok(value) => value,
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            return status;
        }
    };
    if app_dir_text.is_empty() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "app_dir must not be empty",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let override_path = match optional_path(config_path) {
        Ok(path) => path,
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            return status;
        }
    };
    let loaded = if bootstrap != 0 {
        load_or_bootstrap_common_from_env(&app_dir_text, override_path.as_deref())
    } else {
        config_path_with_override(&app_dir_text, override_path.as_deref())
            .and_then(|path| load_from_path::<CommonConfig>(&path))
    };
    let document = match loaded.and_then(|config| config.to_json()) {
        Ok(document) => document,
        Err(error) => {
            write_error_json(
                out_error_json,
                LIBHARNESS_STATUS_CONFIG,
                error.message(),
            );
            return LIBHARNESS_STATUS_CONFIG;
        }
    };
    unsafe { *out_config_json = into_c_string(document) };
    LIBHARNESS_STATUS_OK
}

fn config_resolve_path_ffi(
    app_dir: *const c_char,
    config_path: *const c_char,
    out_path: *mut *mut c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_path.is_null() {
        unsafe { *out_path = ptr::null_mut() };
    }
    if !out_error_json.is_null() {
        unsafe { *out_error_json = ptr::null_mut() };
    }
    if out_path.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "out_path must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let app_dir_text = match required_utf8(app_dir, "app_dir") {
        Ok(value) => value,
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            return status;
        }
    };
    if app_dir_text.is_empty() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "app_dir must not be empty",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let override_path = match optional_path(config_path) {
        Ok(path) => path,
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            return status;
        }
    };
    let resolved = match config_path_with_override(&app_dir_text, override_path.as_deref()) {
        Ok(path) => path,
        Err(error) => {
            write_error_json(
                out_error_json,
                LIBHARNESS_STATUS_CONFIG,
                error.message(),
            );
            return LIBHARNESS_STATUS_CONFIG;
        }
    };
    let Some(resolved_text) = resolved.to_str() else {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_CONFIG,
            "resolved config path is not valid UTF-8",
        );
        return LIBHARNESS_STATUS_CONFIG;
    };
    unsafe { *out_path = into_c_string(resolved_text.to_owned()) };
    LIBHARNESS_STATUS_OK
}

fn optional_path(pointer: *const c_char) -> Result<Option<PathBuf>, (c_int, String)> {
    if pointer.is_null() {
        return Ok(None);
    }
    let text = required_utf8(pointer, "config_path")?;
    Ok(Some(PathBuf::from(text)))
}

fn optional_utf8(pointer: *const c_char, field: &str) -> Result<Option<String>, (c_int, String)> {
    if pointer.is_null() {
        return Ok(None);
    }
    let text = required_utf8(pointer, field)?;
    Ok((!text.is_empty()).then_some(text))
}

fn create_agent_ffi(
    options: *const LibharnessAgentOptions,
    out_agent: *mut *mut LibharnessAgent,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_agent.is_null() {
        unsafe { *out_agent = ptr::null_mut() };
    }
    if !out_error_json.is_null() {
        unsafe { *out_error_json = ptr::null_mut() };
    }
    if out_agent.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "out_agent must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    if options.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "options must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let options_ref = unsafe { &*options };
    match create_agent(options_ref) {
        Ok(agent) => {
            unsafe { *out_agent = Box::into_raw(agent) };
            LIBHARNESS_STATUS_OK
        }
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            status
        }
    }
}

fn run_turn_ffi(
    agent: *mut LibharnessAgent,
    user_content: *const c_char,
    out_report_json: *mut *mut c_char,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if !out_report_json.is_null() {
        unsafe { *out_report_json = ptr::null_mut() };
    }
    if !out_error_json.is_null() {
        unsafe { *out_error_json = ptr::null_mut() };
    }
    if out_report_json.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "out_report_json must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    if agent.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "agent must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let content = match required_utf8(user_content, "user_content") {
        Ok(content) => content,
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            return status;
        }
    };
    let agent_ref = unsafe { &mut *agent };
    match agent_ref.agent.run_turn(content) {
        Ok(report) => {
            let pointer = into_c_string(report_json(&report).to_string());
            unsafe { *out_report_json = pointer };
            LIBHARNESS_STATUS_OK
        }
        Err(error) => {
            let status = agent_error_status(&error);
            let message = redact_secret(&error.to_string(), &agent_ref.secret);
            write_error_json(out_error_json, status, &message);
            status
        }
    }
}

fn create_agent(
    options: &LibharnessAgentOptions,
) -> Result<Box<LibharnessAgent>, (c_int, String)> {
    let config_text = required_utf8(options.config_json, "options.config_json")?;
    let potential_secret = config_secret(&config_text);
    let config = CommonConfig::parse_json(&config_text).map_err(|error| {
        (
            LIBHARNESS_STATUS_CONFIG,
            redact_secret(&error.to_string(), &potential_secret),
        )
    })?;
    let initial_context = optional_utf8(options.initial_context, "options.initial_context")
        .map_err(|(status, message)| (status, redact_secret(&message, &config.api_token)))?;
    let tools_text = required_utf8(options.tools_json, "options.tools_json")?;
    let tools = parse_tools(&tools_text).map_err(|(status, message)| {
        (status, redact_secret(&message, &config.api_token))
    })?;
    if !tools.is_empty() && options.tool_executor.is_none() {
        return Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "invalid tools: tool_executor is required when tools are defined".to_owned(),
        ));
    }
    let mut registry = ToolRegistry::new();
    for tool in tools {
        registry
            .register(CallbackTool {
                name: tool.name,
                description: tool.description,
                parameters: tool.parameters,
                executor: options.tool_executor,
                user_data: options.user_data,
            })
            .map_err(|error| {
                (
                    LIBHARNESS_STATUS_CONFIG,
                    redact_secret(&format!("invalid tools: {error}"), &config.api_token),
                )
            })?;
    }
    let endpoint = EndpointConfig::new(config.base_url.clone(), config.api_token.clone());
    let model = ModelOptions::new(config.model.clone());
    let agent_config = AgentConfig::new(endpoint, model)
        .with_system_prompt(config.system_prompt.clone())
        .with_initial_context(initial_context.unwrap_or_default());
    let budget = ContextBudget::new(config.context_window_tokens, config.reserved_output_tokens)
        .with_safety_margin_tokens(config.safety_margin_tokens)
        .with_max_tool_output_bytes(config.max_tool_output_bytes);
    let agent = Agent::builder(agent_config, budget)
        .with_registry(registry)
        .with_observer(CallbackObserver::new(options.observer, options.user_data))
        .with_policy(CallbackPolicy::new(options.policy, options.user_data))
        .with_max_tool_rounds(config.max_tool_rounds)
        .build()
        .map_err(|error| {
            let status = agent_error_status(&error);
            (status, redact_secret(&error.to_string(), &config.api_token))
        })?;
    Ok(Box::new(LibharnessAgent {
        agent,
        secret: config.api_token,
    }))
}

fn parse_tools(tools_json: &str) -> Result<Vec<ParsedTool>, (c_int, String)> {
    let value: Value = serde_json::from_str(tools_json).map_err(|error| {
        (
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            format!("invalid tools: {error}"),
        )
    })?;
    let entries = value.as_array().ok_or_else(|| {
        (
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "invalid tools: top-level value must be an array".to_owned(),
        )
    })?;
    let mut tools = Vec::with_capacity(entries.len());
    let mut names = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let tool = parse_tool_entry(index, entry)?;
        if !names.insert(tool.name.clone()) {
            return Err((
                LIBHARNESS_STATUS_INVALID_ARGUMENT,
                format!("invalid tools: duplicate tool name '{}'", tool.name),
            ));
        }
        tools.push(tool);
    }
    Ok(tools)
}

fn parse_tool_entry(index: usize, entry: &Value) -> Result<ParsedTool, (c_int, String)> {
    let object = entry
        .as_object()
        .ok_or_else(|| invalid_tool(index, "must be an object"))?;
    for key in object.keys() {
        if key != "type" && key != "function" {
            return Err(invalid_tool(
                index,
                &format!("has unknown field '{key}'"),
            ));
        }
    }
    match object.get("type") {
        Some(Value::String(kind)) if kind == "function" => {}
        Some(_) => return Err(invalid_tool(index, "type must be 'function'")),
        None => return Err(invalid_tool(index, "missing required field 'type'")),
    }
    let function = object
        .get("function")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_tool(index, "function must be an object"))?;
    for key in function.keys() {
        if !matches!(key.as_str(), "name" | "description" | "parameters") {
            return Err(invalid_tool(
                index,
                &format!("function has unknown field '{key}'"),
            ));
        }
    }
    let name = match function.get("name") {
        Some(Value::String(name)) => name.clone(),
        Some(_) => return Err(invalid_tool(index, "function.name must be a string")),
        None => return Err(invalid_tool(index, "missing required field 'function.name'")),
    };
    if name.trim().is_empty() {
        return Err(invalid_tool(index, "function.name must not be empty"));
    }
    if name.as_bytes().contains(&0) {
        return Err(invalid_tool(index, "function.name must not contain NUL"));
    }
    let description = match function.get("description") {
        None => String::new(),
        Some(Value::String(description)) => description.clone(),
        Some(_) => return Err(invalid_tool(index, "function.description must be a string")),
    };
    let parameters = match function.get("parameters") {
        None => empty_parameters(),
        Some(Value::Object(parameters)) => Value::Object(parameters.clone()),
        Some(_) => return Err(invalid_tool(index, "function.parameters must be an object")),
    };
    Ok(ParsedTool {
        name,
        description,
        parameters,
    })
}

fn invalid_tool(index: usize, message: &str) -> (c_int, String) {
    (
        LIBHARNESS_STATUS_INVALID_ARGUMENT,
        format!("invalid tools: entry {index} {message}"),
    )
}

fn required_utf8(pointer: *const c_char, field: &str) -> Result<String, (c_int, String)> {
    if pointer.is_null() {
        return Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            format!("{field} must not be null"),
        ));
    }
    match unsafe { CStr::from_ptr(pointer) }.to_str() {
        Ok(text) => Ok(text.to_owned()),
        Err(_) => Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            format!("{field} must be valid UTF-8"),
        )),
    }
}

fn config_secret(config_text: &str) -> String {
    serde_json::from_str::<Value>(config_text)
        .ok()
        .and_then(|value| {
            value
                .get("apiToken")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

fn agent_error_status(error: &AgentError) -> c_int {
    match error {
        AgentError::Config { .. } => LIBHARNESS_STATUS_CONFIG,
        _ => LIBHARNESS_STATUS_RUNTIME,
    }
}

fn read_deny_reason(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return "denied".to_owned();
    }
    match unsafe { CStr::from_ptr(pointer) }.to_str() {
        Ok(text) if !text.is_empty() => text.to_owned(),
        _ => "denied".to_owned(),
    }
}

fn status_code(status: c_int) -> &'static str {
    match status {
        LIBHARNESS_STATUS_INVALID_ARGUMENT => "invalid_argument",
        LIBHARNESS_STATUS_CONFIG => "config",
        LIBHARNESS_STATUS_RUNTIME => "runtime",
        LIBHARNESS_STATUS_PANIC => "panic",
        _ => "error",
    }
}

fn error_json(status: c_int, message: &str) -> String {
    json!({
        "error": {
            "status": status,
            "code": status_code(status),
            "message": message,
        }
    })
    .to_string()
}

fn into_c_string(text: String) -> *mut c_char {
    if text.as_bytes().contains(&0) {
        return new_internal_error_string();
    }
    match CString::new(text) {
        Ok(value) => value.into_raw(),
        Err(_) => new_internal_error_string(),
    }
}

fn new_internal_error_string() -> *mut c_char {
    match CString::new(INTERNAL_ERROR_JSON) {
        Ok(value) => value.into_raw(),
        Err(_) => ptr::null_mut(),
    }
}

fn write_error_json(out_error_json: *mut *mut c_char, status: c_int, message: &str) {
    if out_error_json.is_null() {
        return;
    }
    let pointer = into_c_string(error_json(status, message));
    unsafe { *out_error_json = pointer };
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

fn pending_call_json(call: &PendingToolCall) -> Value {
    json!({
        "index": call.index,
        "id": call.id,
        "name": call.name,
        "arguments": call.arguments,
    })
}

fn report_json(report: &TurnReport) -> Value {
    json!({
        "content": report.outcome.message.content,
        "reasoning_content": report.outcome.message.reasoning_content,
        "http_status": report.outcome.metadata.http_status,
        "log_id": report.outcome.metadata.log_id,
        "response_id": report.outcome.metadata.response_id,
        "model": report.outcome.metadata.model,
        "finish_reason": report.outcome.metadata.finish_reason,
        "usage": usage_json(&report.outcome.metadata.usage),
        "model_requests": report.model_requests,
        "tool_rounds": report.tool_rounds,
        "tool_calls_handled": report.tool_calls_handled,
        "pruning": {
            "omitted_turns": report.pruning.omitted_turns,
            "omitted_tokens": report.pruning.omitted_tokens,
        },
    })
}

struct CallbackObserverTee {
    callback: unsafe extern "C-unwind" fn(user_data: *mut c_void, event_type: c_int, payload_json: *const c_char),
    user_data: *mut c_void,
}

impl CallbackObserverTee {
    fn new(
        callback: unsafe extern "C-unwind" fn(
            user_data: *mut c_void,
            event_type: c_int,
            payload_json: *const c_char,
        ),
        user_data: *mut c_void,
    ) -> Self {
        Self {
            callback,
            user_data,
        }
    }
}

impl ObserverTee for CallbackObserverTee {
    fn on_event(&mut self, event_type: i32, payload: &Value) {
        let Ok(payload_c) = CString::new(payload.to_string()) else {
            return;
        };
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            (self.callback)(self.user_data, event_type as c_int, payload_c.as_ptr());
        }));
    }
}

#[derive(Clone, Copy)]
struct SessionIoConfig {
    read_line: LineReadCallback,
    write_output: OutputWriteCallback,
    is_tty: IsTtyCallback,
    clear_screen: ClearScreenCallback,
}

struct PreparedSessionRun {
    request: SessionRequest,
    io: Option<SessionIoConfig>,
    user_data: *mut c_void,
    redactor: Redactor,
}

struct CallbackExternalMessages {
    next: ExternalMessageNextCallback,
    ack: ExternalMessageAckCallback,
    wake: ExternalMessageWakeCallback,
    user_data: *mut c_void,
}

impl ExternalMessageProvider for CallbackExternalMessages {
    fn bind_wake(&mut self, wake_fd: c_int) -> Result<bool, String> {
        let Some(wake) = self.wake else {
            return Ok(false);
        };
        match catch_unwind(AssertUnwindSafe(|| unsafe {
            wake(self.user_data, wake_fd);
        })) {
            Ok(()) => Ok(true),
            Err(_) => Err("external message wake callback panicked".to_owned()),
        }
    }

    fn next_message(&mut self) -> Result<Option<SyntheticEvent>, String> {
        let Some(next) = self.next else {
            return Ok(None);
        };
        let pointer = match catch_unwind(AssertUnwindSafe(|| unsafe { next(self.user_data) })) {
            Ok(pointer) => pointer,
            Err(_) => return Err("external message callback panicked".to_owned()),
        };
        if pointer.is_null() {
            return Ok(None);
        }
        let bytes = unsafe { CStr::from_ptr(pointer) }.to_bytes();
        if bytes.len() > MAX_SYNTHETIC_EVENT_FRAME_BYTES {
            return Err(format!(
                "invalid external message frame: exceeds maximum size of {MAX_SYNTHETIC_EVENT_FRAME_BYTES} bytes"
            ));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| {
            "invalid external message frame: not valid UTF-8".to_owned()
        })?;
        SyntheticEvent::parse_frame_json(text).map(Some)
    }

    fn acknowledge(&mut self, message_id: &str) -> Result<(), String> {
        let Some(ack) = self.ack else {
            return Ok(());
        };
        let id = CString::new(message_id)
            .map_err(|_| "external message id contains NUL".to_owned())?;
        match catch_unwind(AssertUnwindSafe(|| unsafe {
            ack(self.user_data, id.as_ptr())
        })) {
            Ok(0) => Ok(()),
            Ok(code) => Err(format!(
                "external message acknowledge callback returned {code}"
            )),
            Err(_) => Err("external message acknowledge callback panicked".to_owned()),
        }
    }
}

struct CallbackInput {
    read_line: LineReadCallback,
    clear_screen: ClearScreenCallback,
    user_data: *mut c_void,
    shutdown: Shutdown,
}

impl LineInput for CallbackInput {
    fn read_line(&mut self, _cancellation: &CancellationToken, _secret: bool) -> ReadOutcome {
        if self.shutdown.is_shutting_down() {
            return ReadOutcome::Shutdown;
        }
        let Some(callback) = self.read_line else {
            return ReadOutcome::Error("line input callback is not configured".to_owned());
        };
        let mut text: *const c_char = ptr::null();
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            callback(self.user_data, &mut text)
        }));
        let code = match outcome {
            Ok(code) => code,
            Err(_) => return ReadOutcome::Error("line input callback panicked".to_owned()),
        };
        match code {
            LIBHARNESS_READ_LINE => {
                if text.is_null() {
                    return ReadOutcome::Error(
                        "line input callback returned null text".to_owned(),
                    );
                }
                match unsafe { CStr::from_ptr(text) }.to_str() {
                    Ok(line) => ReadOutcome::Line(line.to_owned()),
                    Err(_) => ReadOutcome::Error(
                        "line input callback returned non-UTF-8 text".to_owned(),
                    ),
                }
            }
            LIBHARNESS_READ_EOF => ReadOutcome::Eof,
            LIBHARNESS_READ_SHUTDOWN => {
                self.shutdown.request_graceful();
                ReadOutcome::Shutdown
            }
            LIBHARNESS_READ_ERROR => {
                if text.is_null() {
                    return ReadOutcome::Error("line input callback failed".to_owned());
                }
                match unsafe { CStr::from_ptr(text) }.to_str() {
                    Ok(message) if !message.is_empty() => ReadOutcome::Error(message.to_owned()),
                    Ok(_) => ReadOutcome::Error("line input callback failed".to_owned()),
                    Err(_) => ReadOutcome::Error(
                        "line input callback returned non-UTF-8 error".to_owned(),
                    ),
                }
            }
            other => ReadOutcome::Error(format!(
                "line input callback returned unknown status {other}"
            )),
        }
    }

    fn clear_screen(&mut self) -> io::Result<()> {
        let Some(callback) = self.clear_screen else {
            return Ok(());
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            callback(self.user_data)
        }));
        match outcome {
            Ok(0) => Ok(()),
            Ok(_) => Err(io::Error::other("clear screen callback failed")),
            Err(_) => Err(io::Error::other("clear screen callback panicked")),
        }
    }
}

struct CallbackWriter {
    callback: OutputWriteCallback,
    stream: c_int,
    user_data: *mut c_void,
}

impl CallbackWriter {
    fn new(callback: OutputWriteCallback, stream: c_int, user_data: *mut c_void) -> Self {
        Self {
            callback,
            stream,
            user_data,
        }
    }
}

impl Write for CallbackWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let Some(callback) = self.callback else {
            return Err(io::Error::other("output write callback is not configured"));
        };
        let user_data = self.user_data;
        let stream = self.stream;
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            callback(
                user_data,
                stream,
                buffer.as_ptr().cast::<c_char>(),
                buffer.len(),
            )
        }));
        match outcome {
            Ok(0) => Ok(buffer.len()),
            Ok(_) => Err(io::Error::other("output write callback failed")),
            Err(_) => Err(io::Error::other("output write callback panicked")),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn redact_error((status, message): (c_int, String), redactor: &Redactor) -> (c_int, String) {
    (status, redactor.redact(&message))
}

fn optional_present_utf8(
    pointer: *const c_char,
    field: &str,
) -> Result<Option<String>, (c_int, String)> {
    if pointer.is_null() {
        return Ok(None);
    }
    required_utf8(pointer, field).map(Some)
}

fn parse_redaction_secrets(text: &str) -> Result<Vec<String>, (c_int, String)> {
    let value: Value = serde_json::from_str(text).map_err(|error| {
        (
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            format!("invalid redaction_secrets_json: {error}"),
        )
    })?;
    let entries = value.as_array().ok_or_else(|| {
        (
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "invalid redaction_secrets_json: top-level value must be an array".to_owned(),
        )
    })?;
    let mut secrets = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        match entry {
            Value::String(secret) => secrets.push(secret.clone()),
            _ => {
                return Err((
                    LIBHARNESS_STATUS_INVALID_ARGUMENT,
                    format!(
                        "invalid redaction_secrets_json: entry {index} must be a string"
                    ),
                ));
            }
        }
    }
    Ok(secrets)
}

fn query_is_tty(callback: IsTtyCallback, user_data: *mut c_void) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    match catch_unwind(AssertUnwindSafe(|| unsafe { callback(user_data) })) {
        Ok(value) => value != 0,
        Err(_) => false,
    }
}

fn validate_session_request(
    request: &SessionRequest,
    options: &SessionOptions,
) -> Result<(), (c_int, String)> {
    if options.stdout_is_tty {
        theme::check_terminal_colors(options.term.as_deref(), &options.color_probe).map_err(
            |message| (LIBHARNESS_STATUS_CONFIG, message),
        )?;
    }
    Theme::from_config(&request.config, options.stdout_is_tty)
        .map_err(|message| (LIBHARNESS_STATUS_CONFIG, message))?;
    let endpoint = EndpointConfig::new(
        request.config.base_url.clone(),
        request.config.api_token.clone(),
    );
    let model = ModelOptions::new(request.config.model.clone());
    let agent_config = AgentConfig::new(endpoint, model)
        .with_system_prompt(request.config.system_prompt.clone())
        .with_initial_context(request.initial_context.clone());
    let budget = ContextBudget::new(
        request.config.context_window_tokens,
        request.config.reserved_output_tokens,
    )
    .with_safety_margin_tokens(request.config.safety_margin_tokens)
    .with_max_tool_output_bytes(request.config.max_tool_output_bytes);
    validate_initial_context(
        &agent_config,
        &budget,
        &request.registry,
        &request.initial_context,
    )
    .map_err(|error| (agent_error_status(&error), error.to_string()))
}

fn prepare_session_run(
    options: &LibharnessSessionOptions,
) -> Result<PreparedSessionRun, (c_int, String)> {
    let config_text = required_utf8(options.config_json, "options.config_json")?;
    let early_config_redactor = Redactor::new([config_secret(&config_text)]);
    let secrets = optional_present_utf8(
        options.redaction_secrets_json,
        "options.redaction_secrets_json",
    )
    .map_err(|error| redact_error(error, &early_config_redactor))?
    .map(|text| {
        parse_redaction_secrets(&text)
            .map_err(|error| redact_error(error, &early_config_redactor))
    })
    .transpose()?
    .unwrap_or_default();
    let early_redactor = Redactor::for_session(&config_secret(&config_text), &secrets);
    let config = CommonConfig::parse_json(&config_text)
        .map_err(|error| (LIBHARNESS_STATUS_CONFIG, error.to_string()))
        .map_err(|error| redact_error(error, &early_redactor))?;
    let config = config
        .validate()
        .map_err(|error| (LIBHARNESS_STATUS_CONFIG, error.to_string()))
        .map_err(|error| redact_error(error, &early_redactor))?;
    let redactor = Redactor::for_session(&config.api_token, &secrets);
    let initial_context = optional_utf8(options.initial_context, "options.initial_context")
        .map_err(|error| redact_error(error, &redactor))?
        .unwrap_or_default();
    let program_label = required_utf8(options.program_label, "options.program_label")
        .map_err(|error| redact_error(error, &redactor))?;
    if program_label.trim().is_empty() {
        return Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            redactor.redact("options.program_label must not be empty"),
        ));
    }
    let one_shot_prompt = optional_present_utf8(options.one_shot_prompt, "options.one_shot_prompt")
        .map_err(|error| redact_error(error, &redactor))?;
    if let Some(prompt) = &one_shot_prompt {
        if prompt.trim().is_empty() {
            return Err((
                LIBHARNESS_STATUS_INVALID_ARGUMENT,
                redactor.redact("options.one_shot_prompt must not be empty"),
            ));
        }
    }
    let tools_text = required_utf8(options.tools_json, "options.tools_json")
        .map_err(|error| redact_error(error, &redactor))?;
    let tools = parse_tools(&tools_text).map_err(|error| redact_error(error, &redactor))?;
    let build_info = optional_present_utf8(options.build_info_json, "options.build_info_json")
        .map_err(|error| redact_error(error, &redactor))?
        .map(|text| {
            BuildInfo::parse_json(&text).map_err(|error| {
                (
                    LIBHARNESS_STATUS_INVALID_ARGUMENT,
                    redactor.redact(error.message()),
                )
            })
        })
        .transpose()?;
    let config_path = optional_utf8(options.config_path, "options.config_path")
        .map_err(|error| redact_error(error, &redactor))?;
    let has_tools = !tools.is_empty();
    let mut registry = ToolRegistry::new();
    for tool in tools {
        registry
            .register(CallbackTool {
                name: tool.name,
                description: tool.description,
                parameters: tool.parameters,
                executor: options.tool_executor,
                user_data: options.user_data,
            })
            .map_err(|error| {
                (
                    LIBHARNESS_STATUS_CONFIG,
                    redactor.redact(&format!("invalid tools: {error}")),
                )
            })?;
    }
    let mut build_info_tool = BuildInfoTool::new(build_info);
    if let Some(path) = config_path {
        build_info_tool = build_info_tool.with_config_path(path);
    }
    registry.register(build_info_tool).map_err(|error| {
        (
            LIBHARNESS_STATUS_CONFIG,
            redactor.redact(&format!("register build_info tool: {error}")),
        )
    })?;
    if has_tools && options.tool_executor.is_none() {
        return Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            redactor.redact("invalid tools: tool_executor is required when tools are defined"),
        ));
    }
    let io = if options.io.is_null() {
        None
    } else {
        let io_ref = unsafe { &*options.io };
        if io_ref.write_output.is_none() {
            return Err((
                LIBHARNESS_STATUS_INVALID_ARGUMENT,
                redactor.redact("options.io.write_output must not be null"),
            ));
        }
        if one_shot_prompt.is_none() && io_ref.read_line.is_none() {
            return Err((
                LIBHARNESS_STATUS_INVALID_ARGUMENT,
                redactor.redact("options.io.read_line must not be null in REPL mode"),
            ));
        }
        Some(SessionIoConfig {
            read_line: io_ref.read_line,
            write_output: io_ref.write_output,
            is_tty: io_ref.is_tty,
            clear_screen: io_ref.clear_screen,
        })
    };
    let external_messages_enabled = options.external_message_next.is_some()
        || options.external_message_ack.is_some();
    if external_messages_enabled
        && (options.external_message_next.is_none() || options.external_message_ack.is_none())
    {
        return Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            redactor.redact(
                "options.external_message_next and options.external_message_ack must be provided together",
            ),
        ));
    }
    if options.external_message_wake.is_some() && !external_messages_enabled {
        return Err((
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            redactor.redact(
                "options.external_message_wake requires options.external_message_next and options.external_message_ack",
            ),
        ));
    }
    let observer_tee = options
        .observer_tee
        .map(|callback| CallbackObserverTee::new(callback, options.user_data));
    let mut request = SessionRequest::new(
        config,
        registry,
        CallbackPolicy::new(options.policy, options.user_data),
        initial_context,
        program_label,
    );
    if let Some(prompt) = one_shot_prompt {
        request = request.with_one_shot_prompt(prompt);
    }
    request = request.with_redaction_secrets(secrets);
    if let Some(tee) = observer_tee {
        request = request.with_observer_tee(tee);
    }
    if external_messages_enabled {
        request = request.with_external_messages(CallbackExternalMessages {
            next: options.external_message_next,
            ack: options.external_message_ack,
            wake: options.external_message_wake,
            user_data: options.user_data,
        });
    }
    Ok(PreparedSessionRun {
        request,
        io,
        user_data: options.user_data,
        redactor,
    })
}

fn execute_session(prepared: PreparedSessionRun) -> Result<u8, (c_int, String)> {
    let PreparedSessionRun {
        request,
        io,
        user_data,
        redactor,
    } = prepared;
    match io {
        Some(io) => {
            let stdout_is_tty = query_is_tty(io.is_tty, user_data);
            let shutdown = Shutdown::new();
            let options = SessionOptions {
                stdout_is_tty,
                term: None,
                color_probe: ColorProbe::Fixed(Some(256)),
                shutdown: shutdown.clone(),
                live_signals: false,
            };
            validate_session_request(&request, &options)
                .map_err(|error| redact_error(error, &redactor))?;
            let mut input = CallbackInput {
                read_line: io.read_line,
                clear_screen: io.clear_screen,
                user_data,
                shutdown,
            };
            let out = CallbackWriter::new(io.write_output, LIBHARNESS_STREAM_STDOUT, user_data);
            let mut err =
                CallbackWriter::new(io.write_output, LIBHARNESS_STREAM_STDERR, user_data);
            Ok(run_session(request, &mut input, out, &mut err, options))
        }
        None => {
            let stdout_is_tty = theme::stdout_is_tty();
            let term = env::var("TERM").ok();
            let validation_options = SessionOptions {
                stdout_is_tty,
                term: term.clone(),
                color_probe: ColorProbe::Auto,
                shutdown: Shutdown::new(),
                live_signals: true,
            };
            validate_session_request(&request, &validation_options)
                .map_err(|error| redact_error(error, &redactor))?;
            let _handlers = SignalHandlerRestore::install().map_err(|error| {
                (
                    LIBHARNESS_STATUS_RUNTIME,
                    redactor.redact(&format!("install signal handlers: {error}")),
                )
            })?;
            let options = SessionOptions {
                stdout_is_tty,
                term,
                color_probe: ColorProbe::Auto,
                shutdown: Shutdown::new(),
                live_signals: true,
            };
            Ok(run_session_process_io(request, options))
        }
    }
}

fn run_session_ffi(
    options: *const LibharnessSessionOptions,
    out_exit_code: *mut c_int,
    out_error_json: *mut *mut c_char,
) -> c_int {
    if out_exit_code.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "out_exit_code must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    if options.is_null() {
        write_error_json(
            out_error_json,
            LIBHARNESS_STATUS_INVALID_ARGUMENT,
            "options must not be null",
        );
        return LIBHARNESS_STATUS_INVALID_ARGUMENT;
    }
    let options_ref = unsafe { &*options };
    let prepared = match prepare_session_run(options_ref) {
        Ok(prepared) => prepared,
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            return status;
        }
    };
    match execute_session(prepared) {
        Ok(exit_code) => {
            unsafe { *out_exit_code = i32::from(exit_code) };
            LIBHARNESS_STATUS_OK
        }
        Err((status, message)) => {
            write_error_json(out_error_json, status, &message);
            status
        }
    }
}
