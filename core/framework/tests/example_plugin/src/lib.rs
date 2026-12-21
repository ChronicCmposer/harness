use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use framework::{
    AgentError, Tool, ToolRegistry, ToolResult, malformed_arguments, require_object,
};
use serde_json::{Value, json};

pub struct HostState {
    prefix: String,
    calls: AtomicUsize,
}

impl HostState {
    pub fn new(prefix: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            prefix: prefix.into(),
            calls: AtomicUsize::new(0),
        })
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

pub struct GreetTool {
    host: Arc<HostState>,
}

impl GreetTool {
    pub fn new(host: Arc<HostState>) -> Self {
        Self { host }
    }
}

impl Tool for GreetTool {
    fn name(&self) -> &str {
        "example_greet"
    }

    fn description(&self) -> &str {
        "greets a name using the captured host prefix"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"}
            },
            "required": ["name"],
            "additionalProperties": false
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        let object = match require_object(self.name(), arguments) {
            Ok(object) => object,
            Err(result) => return result,
        };
        let Some(name) = object.get("name").and_then(Value::as_str) else {
            return malformed_arguments(self.name(), "name must be a string");
        };
        let call = self.host.calls.fetch_add(1, Ordering::SeqCst) + 1;
        ToolResult::success(format!(
            "{} {name} (call {call})",
            self.host.prefix
        ))
    }
}

pub struct ExamplePlugin {
    host: Arc<HostState>,
}

impl ExamplePlugin {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            host: HostState::new(prefix),
        }
    }

    pub fn host(&self) -> Arc<HostState> {
        Arc::clone(&self.host)
    }

    pub fn install(&self, registry: &mut ToolRegistry) -> Result<(), AgentError> {
        registry.register(GreetTool::new(Arc::clone(&self.host)))
    }
}
