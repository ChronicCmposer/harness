use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::ptr;

use framework::config_file::{
    CommonConfig, config_path_with_override, load_from_path, load_or_bootstrap_common_from_env,
};
use framework::{
    Agent, AgentConfig, AgentError, ContextBudget, ContextPruning, EndpointConfig, ModelOptions,
    Observer, PendingToolCall, Tool, ToolDecision, ToolPolicy, ToolRegistry, ToolResult,
    TurnMetadata, TurnReport, UsageMetadata, empty_parameters, redact_secret,
};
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

const INTERNAL_ERROR_JSON: &str =
    "{\"error\":{\"code\":\"panic\",\"message\":\"internal error\",\"status\":4}}";

pub mod build_info {
    include!(env!("LIBHARNESS_BUILD_INFO_RS"));
}

pub type ToolExecutorCallback = Option<
    unsafe extern "C" fn(
        user_data: *mut c_void,
        tool_name: *const c_char,
        arguments_json: *const c_char,
        out_is_error: *mut c_int,
    ) -> *const c_char,
>;

pub type ObserverCallback = Option<
    unsafe extern "C" fn(
        user_data: *mut c_void,
        event_type: c_int,
        payload_json: *const c_char,
    ),
>;

pub type PolicyCallback = Option<
    unsafe extern "C" fn(
        user_data: *mut c_void,
        tool_call_json: *const c_char,
        out_deny_reason: *mut *const c_char,
    ) -> c_int,
>;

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
