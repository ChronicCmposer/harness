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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatMessage {
    System {
        content: String,
    },
    User {
        content: String,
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
