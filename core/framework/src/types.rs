use serde_json::Value;

use crate::wire;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FunctionCall {
    pub name: String,
    pub arguments: String,
}

impl FunctionCall {
    pub fn new(name: impl Into<String>, arguments: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            arguments: arguments.into(),
        }
    }

    pub fn to_wire_json(&self) -> Value {
        wire::function_call_to_json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub kind: String,
    pub function: FunctionCall,
}

impl ToolCall {
    pub fn function(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind: "function".to_owned(),
            function: FunctionCall::new(name, arguments),
        }
    }

    pub fn to_wire_json(&self) -> Value {
        wire::tool_call_to_json(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

impl ToolDefinition {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            parameters,
        }
    }

    pub fn to_wire_json(&self) -> Value {
        wire::tool_definition_to_json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AssistantMessage {
    pub content: String,
    pub reasoning_content: Option<String>,
    pub tool_calls: Vec<ToolCall>,
}

pub const SYNTHETIC_EVENT_ORIGIN: &str = "external";
pub const MAX_SYNTHETIC_EVENT_FRAME_BYTES: usize = 65_536;
pub const MAX_SYNTHETIC_EVENT_ID_BYTES: usize = 256;
pub const MAX_SYNTHETIC_EVENT_SOURCE_BYTES: usize = 128;
pub const MAX_SYNTHETIC_EVENT_KIND_BYTES: usize = 128;
pub const MAX_SYNTHETIC_EVENT_TEXT_BYTES: usize = 32_768;
pub const MAX_SYNTHETIC_EVENT_METADATA_BYTES: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntheticEvent {
    id: String,
    source: String,
    kind: String,
    text: String,
    metadata: String,
}

impl SyntheticEvent {
    pub fn new(
        id: impl Into<String>,
        source: impl Into<String>,
        kind: impl Into<String>,
        text: impl Into<String>,
        metadata: Value,
    ) -> Result<Self, String> {
        let id = validate_event_field("id", id.into(), MAX_SYNTHETIC_EVENT_ID_BYTES, true)?;
        let source = validate_event_field(
            "source",
            source.into(),
            MAX_SYNTHETIC_EVENT_SOURCE_BYTES,
            true,
        )?;
        let kind = validate_event_field(
            "kind",
            kind.into(),
            MAX_SYNTHETIC_EVENT_KIND_BYTES,
            true,
        )?;
        let text = validate_event_field(
            "text",
            text.into(),
            MAX_SYNTHETIC_EVENT_TEXT_BYTES,
            false,
        )?;
        let metadata = validate_event_metadata(metadata)?;
        Ok(Self {
            id,
            source,
            kind,
            text,
            metadata,
        })
    }

    pub fn parse_frame_json(frame: &str) -> Result<Self, String> {
        if frame.len() > MAX_SYNTHETIC_EVENT_FRAME_BYTES {
            return Err(format!(
                "invalid external message frame: exceeds maximum size of {MAX_SYNTHETIC_EVENT_FRAME_BYTES} bytes"
            ));
        }
        let value: Value = serde_json::from_str(frame).map_err(|_| {
            "invalid external message frame: malformed JSON".to_owned()
        })?;
        let object = value.as_object().ok_or_else(|| {
            "invalid external message frame: top-level value must be a JSON object".to_owned()
        })?;
        for key in object.keys() {
            if !matches!(key.as_str(), "id" | "source" | "kind" | "text" | "metadata") {
                return Err("invalid external message frame: unknown field".to_owned());
            }
        }
        let id = required_event_string(object, "id")?;
        let source = required_event_string(object, "source")?;
        let kind = required_event_string(object, "kind")?;
        let text = required_event_string(object, "text")?;
        let metadata = object.get("metadata").cloned().ok_or_else(|| {
            "invalid external message frame: `metadata` must be a JSON object".to_owned()
        })?;
        Self::new(id, source, kind, text, metadata)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn metadata_json(&self) -> &str {
        &self.metadata
    }

    pub fn origin(&self) -> &'static str {
        SYNTHETIC_EVENT_ORIGIN
    }

    pub fn rendered_content(&self) -> String {
        let quote = |value: &str| Value::String(value.to_owned()).to_string();
        format!(
            "[synthetic_event origin={} source={} kind={} id={} metadata={}]\n{}\n[/synthetic_event]",
            quote(self.origin()),
            quote(&self.source),
            quote(&self.kind),
            quote(&self.id),
            self.metadata,
            self.text
        )
    }

    pub fn frame_json(&self) -> String {
        let quote = |value: &str| Value::String(value.to_owned()).to_string();
        format!(
            "{{\"id\":{},\"source\":{},\"kind\":{},\"text\":{},\"metadata\":{}}}",
            quote(&self.id),
            quote(&self.source),
            quote(&self.kind),
            quote(&self.text),
            self.metadata
        )
    }
}

fn required_event_string(object: &serde_json::Map<String, Value>, field: &str) -> Result<String, String> {
    object
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            format!("invalid external message frame: `{field}` must be a non-empty string")
        })
}

fn validate_event_field(
    field: &str,
    value: String,
    max_bytes: usize,
    reject_control: bool,
) -> Result<String, String> {
    if value.trim().is_empty() {
        return Err(format!(
            "invalid external message frame: `{field}` must be a non-empty string"
        ));
    }
    if value.len() > max_bytes {
        return Err(format!(
            "invalid external message frame: `{field}` exceeds {max_bytes} bytes"
        ));
    }
    if reject_control && value.chars().any(char::is_control) {
        return Err(format!(
            "invalid external message frame: `{field}` must not contain control characters"
        ));
    }
    Ok(value)
}

fn validate_event_metadata(metadata: Value) -> Result<String, String> {
    if !metadata.is_object() {
        return Err(
            "invalid external message frame: `metadata` must be a JSON object".to_owned(),
        );
    }
    let serialized = serde_json::to_string(&metadata).map_err(|_| {
        "invalid external message frame: `metadata` could not be serialized".to_owned()
    })?;
    if serialized.len() > MAX_SYNTHETIC_EVENT_METADATA_BYTES {
        return Err(format!(
            "invalid external message frame: `metadata` exceeds {MAX_SYNTHETIC_EVENT_METADATA_BYTES} bytes"
        ));
    }
    Ok(serialized)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatMessage {
    System {
        content: String,
    },
    User {
        content: String,
    },
    SyntheticEvent {
        event: SyntheticEvent,
    },
    Assistant {
        content: Option<String>,
        reasoning_content: Option<String>,
        tool_calls: Vec<ToolCall>,
    },
    Tool {
        tool_call_id: String,
        content: String,
    },
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self::System {
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::User {
            content: content.into(),
        }
    }

    pub fn synthetic_event(event: SyntheticEvent) -> Self {
        Self::SyntheticEvent { event }
    }

    pub fn assistant(
        content: impl Into<String>,
        reasoning_content: Option<String>,
        tool_calls: Vec<ToolCall>,
    ) -> Self {
        Self::Assistant {
            content: Some(content.into()),
            reasoning_content,
            tool_calls,
        }
    }

    pub fn from_assistant(message: &AssistantMessage) -> Self {
        Self::Assistant {
            content: Some(message.content.clone()),
            reasoning_content: message.reasoning_content.clone(),
            tool_calls: message.tool_calls.clone(),
        }
    }

    pub fn tool(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self::Tool {
            tool_call_id: tool_call_id.into(),
            content: content.into(),
        }
    }

    pub fn to_wire_json(&self) -> Value {
        wire::chat_message_to_json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub content: String,
    pub is_error: bool,
}

impl ToolResult {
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

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsageMetadata {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub cached_tokens: u64,
    pub cache_write_tokens: u64,
    pub reasoning_tokens: u64,
    pub cost: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnMetadata {
    pub http_status: Option<u16>,
    pub log_id: Option<String>,
    pub response_id: Option<String>,
    pub model: Option<String>,
    pub finish_reason: Option<String>,
    pub usage: UsageMetadata,
    pub rate_limit_headers: Vec<(String, String)>,
    pub retry_after: Option<String>,
    pub retry_after_ms: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnOutcome {
    pub message: AssistantMessage,
    pub metadata: TurnMetadata,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContextPruning {
    pub omitted_turns: usize,
    pub omitted_tokens: usize,
}
