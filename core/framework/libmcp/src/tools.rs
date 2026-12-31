use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};

use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

use crate::error::ApiError;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

impl ToolDefinition {
    pub fn to_mcp_tool(&self) -> Tool {
        let schema = match &self.parameters {
            Value::Object(map) => map.clone(),
            _ => JsonObject::new(),
        };
        Tool::new(
            self.name.clone(),
            self.description.clone(),
            schema,
        )
    }
}

pub fn empty_parameters() -> Value {
    json!({"type": "object", "properties": {}})
}

pub fn parse_tools_json(tools_json: &str) -> Result<Vec<ToolDefinition>, ApiError> {
    let value: Value = serde_json::from_str(tools_json)
        .map_err(|error| ApiError::config(format!("invalid tools: {error}")))?;
    let entries = value
        .as_array()
        .ok_or_else(|| ApiError::config("invalid tools: top-level value must be an array"))?;
    let mut tools = Vec::with_capacity(entries.len());
    let mut names = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let tool = parse_tool_entry(index, entry)?;
        if !names.insert(tool.name.clone()) {
            return Err(ApiError::config(format!(
                "invalid tools: duplicate tool name '{}'",
                tool.name
            )));
        }
        tools.push(tool);
    }
    Ok(tools)
}

fn parse_tool_entry(index: usize, entry: &Value) -> Result<ToolDefinition, ApiError> {
    let object = entry
        .as_object()
        .ok_or_else(|| invalid_tool(index, "must be an object"))?;
    for key in object.keys() {
        if key != "type" && key != "function" {
            return Err(invalid_tool(index, &format!("has unknown field '{key}'")));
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
    Ok(ToolDefinition {
        name,
        description,
        parameters,
    })
}

fn invalid_tool(index: usize, message: &str) -> ApiError {
    ApiError::config(format!("invalid tools: entry {index} {message}"))
}

struct GateState {
    closed: bool,
    active: usize,
}

pub struct CallbackGate {
    state: Mutex<GateState>,
    condvar: Condvar,
}

impl CallbackGate {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(GateState {
                closed: false,
                active: 0,
            }),
            condvar: Condvar::new(),
        }
    }

    pub fn close(&self) {
        let mut state = self.lock_state();
        state.closed = true;
        self.condvar.notify_all();
    }

    pub fn enter(self: &Arc<Self>) -> Option<CallbackGuard> {
        let mut state = self.lock_state();
        if state.closed {
            return None;
        }
        state.active += 1;
        Some(CallbackGuard {
            gate: Arc::clone(self),
        })
    }

    pub fn wait_for_zero(&self, timeout: Option<std::time::Duration>) -> bool {
        let mut state = self.lock_state();
        match timeout {
            Some(limit) => {
                let deadline = std::time::Instant::now() + limit;
                while state.active > 0 {
                    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                    if remaining.is_zero() {
                        return false;
                    }
                    let (next, wait) = match self.condvar.wait_timeout(state, remaining) {
                        Ok(result) => result,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    state = next;
                    if wait.timed_out() && state.active > 0 {
                        return false;
                    }
                }
                true
            }
            None => {
                while state.active > 0 {
                    state = match self.condvar.wait(state) {
                        Ok(state) => state,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                }
                true
            }
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub struct CallbackGuard {
    gate: Arc<CallbackGate>,
}

impl Drop for CallbackGuard {
    fn drop(&mut self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.active -= 1;
        self.gate.condvar.notify_all();
    }
}

pub struct CallbackToolExecutor {
    callback: unsafe extern "C-unwind" fn(
        *mut c_void,
        *const c_char,
        *const c_char,
        *const c_char,
        *mut c_int,
    ) -> *const c_char,
    user_data: *mut c_void,
    gate: Arc<CallbackGate>,
}

unsafe impl Send for CallbackToolExecutor {}

unsafe impl Sync for CallbackToolExecutor {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub content: String,
    pub is_error: bool,
}

impl ToolOutcome {
    pub fn success(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
        }
    }

    pub fn error(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
        }
    }
}

impl CallbackToolExecutor {
    pub fn new(
        callback: unsafe extern "C-unwind" fn(
            *mut c_void,
            *const c_char,
            *const c_char,
            *const c_char,
            *mut c_int,
        ) -> *const c_char,
        user_data: *mut c_void,
        gate: Arc<CallbackGate>,
    ) -> Self {
        Self {
            callback,
            user_data,
            gate,
        }
    }

    pub fn execute(
        &self,
        tool_name: &str,
        arguments_json: &str,
        metadata_json: &str,
    ) -> ToolOutcome {
        let Some(_guard) = self.gate.enter() else {
            return ToolOutcome::error(format!("{tool_name}: server is stopping"));
        };
        let Ok(name_c) = CString::new(tool_name) else {
            return ToolOutcome::error(format!("{tool_name}: tool name is invalid"));
        };
        let Ok(arguments_c) = CString::new(arguments_json) else {
            return ToolOutcome::error(format!("{tool_name}: arguments are invalid"));
        };
        let Ok(metadata_c) = CString::new(metadata_json) else {
            return ToolOutcome::error(format!("{tool_name}: request metadata is invalid"));
        };
        let mut is_error: c_int = 0;
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            (self.callback)(
                self.user_data,
                name_c.as_ptr(),
                arguments_c.as_ptr(),
                metadata_c.as_ptr(),
                &mut is_error,
            )
        }));
        let raw = match outcome {
            Ok(raw) => raw,
            Err(_) => return ToolOutcome::error(format!("{tool_name}: tool executor panicked")),
        };
        if raw.is_null() {
            return ToolOutcome::error(format!("{tool_name}: tool executor returned null"));
        }
        let content = match unsafe { CStr::from_ptr(raw) }.to_str() {
            Ok(text) => text.to_owned(),
            Err(_) => {
                return ToolOutcome::error(format!(
                    "{tool_name}: tool executor returned non-UTF-8 content"
                ));
            }
        };
        if is_error != 0 {
            ToolOutcome::error(content)
        } else {
            ToolOutcome::success(content)
        }
    }
}
