use serde_json::{Map, Value, json};

use crate::cancel::CancellationToken;
use crate::error::AgentError;
use crate::types::{ToolDefinition, ToolResult};

pub trait Tool: Send + Sync {
    fn name(&self) -> &str;

    fn description(&self) -> &str;

    fn parameters(&self) -> Value;

    fn execute(&self, arguments: &Value) -> ToolResult;

    fn execute_cancellable(
        &self,
        arguments: &Value,
        _cancellation: &CancellationToken,
    ) -> ToolResult {
        self.execute(arguments)
    }

    fn parallel_safe(&self) -> bool {
        false
    }
}

pub fn empty_parameters() -> Value {
    json!({"type": "object", "properties": {}})
}

pub fn malformed_arguments(tool: &str, detail: &str) -> ToolResult {
    ToolResult::error(format!("{tool}: {detail}"))
}

pub fn require_object<'a>(
    tool: &str,
    arguments: &'a Value,
) -> Result<&'a Map<String, Value>, ToolResult> {
    arguments
        .as_object()
        .ok_or_else(|| malformed_arguments(tool, "arguments must be a JSON object"))
}

pub fn parse_arguments(tool: &str, raw: &str) -> Result<Value, ToolResult> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let value: Value = serde_json::from_str(trimmed)
        .map_err(|error| malformed_arguments(tool, &format!("invalid JSON arguments: {error}")))?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(malformed_arguments(tool, "arguments must be a JSON object"))
    }
}

pub fn tool_definition(tool: &dyn Tool) -> Value {
    ToolDefinition::new(tool.name(), tool.description(), tool.parameters()).to_wire_json()
}

#[derive(Default)]
pub struct ToolRegistry {
    tools: Vec<Box<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: impl Tool + 'static) -> Result<(), AgentError> {
        let name = tool.name();
        if name.trim().is_empty() {
            return Err(AgentError::config("tool name must not be empty"));
        }
        if self.get(name).is_some() {
            return Err(AgentError::config(format!(
                "tool '{name}' is already registered"
            )));
        }
        self.tools.push(Box::new(tool));
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.tools
            .iter()
            .find(|tool| tool.name() == name)
            .map(|tool| tool.as_ref())
    }

    pub fn names(&self) -> Vec<&str> {
        self.tools.iter().map(|tool| tool.name()).collect()
    }

    pub fn definitions(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|tool| tool_definition(tool.as_ref()))
            .collect()
    }

    pub fn openai_tools(&self) -> Value {
        Value::Array(self.definitions())
    }

    pub fn execute(&self, name: &str, arguments: &Value) -> ToolResult {
        self.execute_cancellable(name, arguments, &CancellationToken::new())
    }

    pub fn execute_cancellable(
        &self,
        name: &str,
        arguments: &Value,
        cancellation: &CancellationToken,
    ) -> ToolResult {
        let Some(tool) = self.get(name) else {
            return malformed_arguments(name, "unknown tool");
        };
        if let Err(result) = require_object(name, arguments) {
            return result;
        }
        tool.execute_cancellable(arguments, cancellation)
    }

    pub fn execute_raw(&self, name: &str, raw: &str) -> ToolResult {
        self.execute_raw_cancellable(name, raw, &CancellationToken::new())
    }

    pub fn execute_raw_cancellable(
        &self,
        name: &str,
        raw: &str,
        cancellation: &CancellationToken,
    ) -> ToolResult {
        let Some(tool) = self.get(name) else {
            return malformed_arguments(name, "unknown tool");
        };
        match parse_arguments(name, raw) {
            Ok(arguments) => tool.execute_cancellable(&arguments, cancellation),
            Err(result) => result,
        }
    }

    pub fn execute_sequential(&self, calls: &[(String, String)]) -> Vec<ToolResult> {
        calls
            .iter()
            .map(|(name, arguments)| self.execute_raw(name, arguments))
            .collect()
    }
}
