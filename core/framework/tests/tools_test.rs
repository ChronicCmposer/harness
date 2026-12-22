use example_plugin::ExamplePlugin;
use framework::{
    Tool, ToolRegistry, ToolResult, empty_parameters, malformed_arguments, parse_arguments,
    require_object, tool_definition,
};
use serde_json::{Value, json};

struct EchoTool {
    name: &'static str,
    parallel_safe: bool,
}

impl EchoTool {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            parallel_safe: false,
        }
    }

    fn parallel(mut self) -> Self {
        self.parallel_safe = true;
        self
    }
}

impl Tool for EchoTool {
    fn name(&self) -> &str {
        self.name
    }

    fn description(&self) -> &str {
        "echoes the message argument"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "message": {"type": "string"}
            },
            "required": ["message"]
        })
    }

    fn execute(&self, arguments: &Value) -> ToolResult {
        let object = match require_object(self.name(), arguments) {
            Ok(object) => object,
            Err(result) => return result,
        };
        match object.get("message").and_then(Value::as_str) {
            Some(message) => ToolResult::success(message),
            None => malformed_arguments(self.name(), "message must be a string"),
        }
    }

    fn parallel_safe(&self) -> bool {
        self.parallel_safe
    }
}

struct FailingTool;

impl Tool for FailingTool {
    fn name(&self) -> &str {
        "fail"
    }

    fn description(&self) -> &str {
        "always fails"
    }

    fn parameters(&self) -> Value {
        empty_parameters()
    }

    fn execute(&self, _arguments: &Value) -> ToolResult {
        ToolResult::error("boom")
    }
}

fn assert_object_safe_send_sync(tool: Box<dyn Tool>) -> Box<dyn Tool> {
    fn assert_send_sync<T: Send + Sync + ?Sized>() {}
    assert_send_sync::<dyn Tool>();
    tool
}

#[test]
fn tool_is_object_safe_send_sync_with_default_parallel_safe_false() {
    let tool = assert_object_safe_send_sync(Box::new(EchoTool::new("echo")));
    assert!(!tool.parallel_safe());
    let parallel = EchoTool::new("echo").parallel();
    assert!(parallel.parallel_safe());
}

#[test]
fn tool_definition_matches_openai_function_shape() {
    let tool = EchoTool::new("echo");
    assert_eq!(
        tool_definition(&tool),
        json!({
            "type": "function",
            "function": {
                "name": "echo",
                "description": "echoes the message argument",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "message": {"type": "string"}
                    },
                    "required": ["message"]
                }
            }
        })
    );
    assert_eq!(empty_parameters(), json!({"type": "object", "properties": {}}));
}

#[test]
fn registry_preserves_registration_order_and_looks_up_by_name() {
    let mut registry = ToolRegistry::new();
    registry.register(EchoTool::new("first")).expect("register first");
    registry.register(FailingTool).expect("register fail");
    registry.register(EchoTool::new("third")).expect("register third");

    assert_eq!(registry.names(), vec!["first", "fail", "third"]);
    assert!(registry.get("fail").is_some());
    assert!(registry.get("missing").is_none());
    assert_eq!(registry.get("first").expect("first exists").name(), "first");
    assert_eq!(
        registry.definitions(),
        vec![
            tool_definition(&EchoTool::new("first")),
            tool_definition(&FailingTool),
            tool_definition(&EchoTool::new("third")),
        ]
    );
    assert_eq!(
        registry.openai_tools(),
        Value::Array(registry.definitions())
    );
}

#[test]
fn registry_rejects_empty_and_duplicate_names() {
    let mut registry = ToolRegistry::new();
    let empty = registry.register(EchoTool::new("  ")).expect_err("empty name");
    assert_eq!(empty.to_string(), "config error: tool name must not be empty");
    assert!(registry.names().is_empty());

    registry.register(EchoTool::new("echo")).expect("register echo");
    let duplicate = registry
        .register(EchoTool::new("echo").parallel())
        .expect_err("duplicate name");
    assert_eq!(
        duplicate.to_string(),
        "config error: tool 'echo' is already registered"
    );
    assert_eq!(registry.names(), vec!["echo"]);
    assert!(!registry.get("echo").expect("echo exists").parallel_safe());
}

#[test]
fn registry_returns_error_results_for_unknown_and_malformed_calls() {
    let mut registry = ToolRegistry::new();
    registry.register(EchoTool::new("echo")).expect("register echo");

    let unknown = registry.execute_raw("missing", "{}");
    assert!(unknown.is_error);
    assert_eq!(unknown.content, "missing: unknown tool");

    let invalid_json = registry.execute_raw("echo", "{not json");
    assert!(invalid_json.is_error);
    assert!(invalid_json.content.starts_with("echo: invalid JSON arguments:"));

    let non_object = registry.execute_raw("echo", "[1,2]");
    assert!(non_object.is_error);
    assert_eq!(non_object.content, "echo: arguments must be a JSON object");

    let direct = registry.execute("echo", &json!("string"));
    assert!(direct.is_error);
    assert_eq!(direct.content, "echo: arguments must be a JSON object");

    let missing_field = registry.execute_raw("echo", "{}");
    assert!(missing_field.is_error);
    assert_eq!(missing_field.content, "echo: message must be a string");
}

#[test]
fn registry_executes_success_and_error_results_with_empty_and_typed_arguments() {
    let mut registry = ToolRegistry::new();
    registry.register(EchoTool::new("echo")).expect("register echo");
    registry.register(FailingTool).expect("register fail");

    let ok = registry.execute_raw("echo", "{\"message\":\"hello\"}");
    assert_eq!(ok, ToolResult::success("hello"));
    assert!(!ok.is_error);

    let empty_ok = registry.execute_raw("fail", "");
    assert_eq!(empty_ok, ToolResult::error("boom"));
    assert!(empty_ok.is_error);

    let calls = vec![
        ("echo".to_owned(), "{\"message\":\"a\"}".to_owned()),
        ("missing".to_owned(), "{}".to_owned()),
        ("fail".to_owned(), "   ".to_owned()),
    ];
    let results = registry.execute_sequential(&calls);
    assert_eq!(
        results,
        vec![
            ToolResult::success("a"),
            ToolResult::error("missing: unknown tool"),
            ToolResult::error("boom"),
        ]
    );
}

#[test]
fn parse_arguments_accepts_empty_and_object_json_only() {
    assert_eq!(parse_arguments("t", "  ").expect("empty"), json!({}));
    assert_eq!(
        parse_arguments("t", " {\"a\": 1} ").expect("object"),
        json!({"a": 1})
    );
    let array = parse_arguments("t", "[]").expect_err("array");
    assert!(array.is_error);
    assert_eq!(array.content, "t: arguments must be a JSON object");
    let scalar = parse_arguments("t", "42").expect_err("scalar");
    assert!(scalar.is_error);
    assert_eq!(scalar.content, "t: arguments must be a JSON object");
}

#[test]
fn example_plugin_registers_tool_with_captured_host_state() {
    let plugin = ExamplePlugin::new("Hello");
    let host = plugin.host();
    let mut registry = ToolRegistry::new();
    plugin.install(&mut registry).expect("install plugin");

    assert_eq!(registry.names(), vec!["example_greet"]);
    assert_eq!(host.call_count(), 0);

    let first = registry.execute_raw("example_greet", "{\"name\":\"Ada\"}");
    assert_eq!(first, ToolResult::success("Hello Ada (call 1)"));
    let second = registry.execute("example_greet", &json!({"name": "Grace"}));
    assert_eq!(second, ToolResult::success("Hello Grace (call 2)"));
    assert_eq!(host.call_count(), 2);

    let malformed = registry.execute_raw("example_greet", "{\"name\": 7}");
    assert!(malformed.is_error);
    assert_eq!(malformed.content, "example_greet: name must be a string");
    assert_eq!(host.call_count(), 2);

    let definition = &registry.definitions()[0];
    assert_eq!(definition["function"]["name"], json!("example_greet"));
    assert_eq!(
        definition["function"]["parameters"]["required"],
        json!(["name"])
    );
}

#[test]
fn multiple_plugins_capture_independent_state() {
    let first = ExamplePlugin::new("One");
    let second = ExamplePlugin::new("Two");
    let mut first_registry = ToolRegistry::new();
    let mut second_registry = ToolRegistry::new();
    first.install(&mut first_registry).expect("install first");
    second.install(&mut second_registry).expect("install second");

    assert_eq!(
        first_registry.execute_raw("example_greet", "{\"name\":\"Ada\"}"),
        ToolResult::success("One Ada (call 1)")
    );
    assert_eq!(
        second_registry.execute_raw("example_greet", "{\"name\":\"Grace\"}"),
        ToolResult::success("Two Grace (call 1)")
    );
    assert_eq!(first.host().call_count(), 1);
    assert_eq!(second.host().call_count(), 1);

    let duplicate = second.install(&mut first_registry).expect_err("duplicate tool");
    assert!(duplicate.to_string().contains("already registered"));
    assert_eq!(first.host().call_count(), 1);
    assert_eq!(second.host().call_count(), 1);
}

struct CancellationAwareTool {
    observed: std::sync::Arc<std::sync::Mutex<Vec<bool>>>,
}

impl Tool for CancellationAwareTool {
    fn name(&self) -> &str {
        "aware"
    }

    fn description(&self) -> &str {
        "reports the cancellation token state"
    }

    fn parameters(&self) -> Value {
        empty_parameters()
    }

    fn execute(&self, _arguments: &Value) -> ToolResult {
        ToolResult::success("plain")
    }

    fn execute_cancellable(
        &self,
        _arguments: &Value,
        cancellation: &framework::CancellationToken,
    ) -> ToolResult {
        let cancelled = cancellation.is_cancelled();
        self.observed
            .lock()
            .expect("observed lock")
            .push(cancelled);
        if cancelled {
            ToolResult::error("cancelled")
        } else {
            ToolResult::success("active")
        }
    }
}

#[test]
fn default_execute_cancellable_delegates_to_execute() {
    let tool = EchoTool::new("echo");
    let cancelled = framework::CancellationToken::new();
    cancelled.cancel();
    let direct = tool.execute_cancellable(&json!({"message": "hello"}), &cancelled);
    assert_eq!(direct, ToolResult::success("hello"));
    let mut registry = ToolRegistry::new();
    registry.register(EchoTool::new("echo")).expect("register echo");
    let dispatched = registry.execute_cancellable("echo", &json!({"message": "via registry"}), &cancelled);
    assert_eq!(dispatched, ToolResult::success("via registry"));
}

#[test]
fn registry_dispatches_cancellable_hook_with_token_state() {
    let observed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut registry = ToolRegistry::new();
    registry
        .register(CancellationAwareTool {
            observed: std::sync::Arc::clone(&observed),
        })
        .expect("register aware");

    let active = framework::CancellationToken::new();
    assert_eq!(
        registry.execute_cancellable("aware", &json!({}), &active),
        ToolResult::success("active")
    );
    assert_eq!(
        registry.execute("aware", &json!({})),
        ToolResult::success("active")
    );

    let cancelled = framework::CancellationToken::new();
    cancelled.cancel();
    let by_value = registry.execute_cancellable("aware", &json!({}), &cancelled);
    assert_eq!(by_value, ToolResult::error("cancelled"));
    let by_raw = registry.execute_raw_cancellable("aware", "{}", &cancelled);
    assert_eq!(by_raw, ToolResult::error("cancelled"));

    let malformed = registry.execute_raw_cancellable("aware", "[1]", &cancelled);
    assert_eq!(malformed, ToolResult::error("aware: arguments must be a JSON object"));
    let unknown = registry.execute_cancellable("missing", &json!({}), &cancelled);
    assert_eq!(unknown, ToolResult::error("missing: unknown tool"));

    assert_eq!(
        *observed.lock().expect("observed lock"),
        vec![false, false, true, true]
    );
    assert_eq!(
        registry.get("aware").expect("aware exists").execute(&json!({})),
        ToolResult::success("plain")
    );
}
