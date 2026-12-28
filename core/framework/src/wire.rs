use std::fmt;
use std::fs::File;
use std::io::Read;

use serde_json::{Map, Value, json};

use crate::config::{EndpointConfig, ModelOptions, ToolChoice};
use crate::error::{AgentError, strip_url_userinfo};
use crate::types::{ChatMessage, FunctionCall, ToolCall, ToolDefinition};

pub const CHAT_COMPLETIONS_PATH: &str = "/chat/completions";
pub const SESSION_HEADER: &str = "x-opencode-session";
pub const USER_AGENT: &str = "harness-framework/0.1.0";

pub fn new_session_id() -> Result<String, AgentError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0u8; 16];
    File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| AgentError::config(format!("generate session id: {error}")))?;
    let mut id = String::with_capacity(36);
    id.push_str("ses_");
    for byte in bytes {
        id.push(HEX[(byte >> 4) as usize] as char);
        id.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Ok(id)
}

pub(crate) fn function_call_to_json(call: &FunctionCall) -> Value {
    json!({
        "name": call.name,
        "arguments": call.arguments,
    })
}

pub(crate) fn tool_call_to_json(call: &ToolCall) -> Value {
    let kind = if call.kind.is_empty() {
        "function"
    } else {
        call.kind.as_str()
    };
    json!({
        "id": call.id,
        "type": kind,
        "function": function_call_to_json(&call.function),
    })
}

pub(crate) fn tool_definition_to_json(definition: &ToolDefinition) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": definition.name,
            "description": definition.description,
            "parameters": definition.parameters,
        }
    })
}

pub(crate) fn chat_message_to_json(message: &ChatMessage) -> Value {
    match message {
        ChatMessage::System { content } => json!({
            "role": "system",
            "content": content,
        }),
        ChatMessage::User { content } => json!({
            "role": "user",
            "content": content,
        }),
        ChatMessage::SyntheticEvent { event } => json!({
            "role": "user",
            "content": event.rendered_content(),
        }),
        ChatMessage::Assistant {
            content,
            reasoning_content,
            tool_calls,
        } => {
            let mut object = Map::new();
            object.insert("role".to_owned(), Value::String("assistant".to_owned()));
            object.insert(
                "content".to_owned(),
                Value::String(content.clone().unwrap_or_default()),
            );
            if !tool_calls.is_empty() {
                object.insert(
                    "tool_calls".to_owned(),
                    Value::Array(tool_calls.iter().map(tool_call_to_json).collect()),
                );
            }
            if let Some(reasoning) = reasoning_content {
                object.insert(
                    "reasoning_content".to_owned(),
                    Value::String(reasoning.clone()),
                );
            }
            Value::Object(object)
        }
        ChatMessage::Tool {
            tool_call_id,
            content,
        } => json!({
            "role": "tool",
            "tool_call_id": tool_call_id,
            "content": content,
        }),
    }
}

pub(crate) fn tool_choice_to_json(choice: &ToolChoice) -> Value {
    match choice {
        ToolChoice::Auto => Value::String("auto".to_owned()),
        ToolChoice::None => Value::String("none".to_owned()),
        ToolChoice::Required => Value::String("required".to_owned()),
        ToolChoice::Function(name) => json!({
            "type": "function",
            "function": {
                "name": name,
            }
        }),
    }
}

#[derive(Clone, PartialEq)]
pub struct ChatRequestSpec {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Value,
}

impl fmt::Debug for ChatRequestSpec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, _)| (name.as_str(), "<redacted>"))
            .collect();
        let safe_url = strip_url_userinfo(&self.url);
        formatter
            .debug_struct("ChatRequestSpec")
            .field("url", &safe_url)
            .field("headers", &headers)
            .field("body", &"<redacted>")
            .finish()
    }
}

pub struct ChatRequestInput<'a> {
    pub endpoint: &'a EndpointConfig,
    pub options: &'a ModelOptions,
    pub system_prompt: Option<&'a str>,
    pub messages: &'a [ChatMessage],
    pub tools: &'a [ToolDefinition],
    pub session_header: Option<(&'a str, &'a str)>,
}

pub fn join_url(base_url: &str, path: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if path.starts_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

pub fn build_body(
    options: &ModelOptions,
    system_prompt: Option<&str>,
    messages: &[ChatMessage],
    tools: &[ToolDefinition],
) -> Result<Value, AgentError> {
    options.validate()?;
    let has_system_prompt = system_prompt.is_some_and(|prompt| !prompt.is_empty());
    let mut wire_messages = Vec::with_capacity(messages.len() + usize::from(has_system_prompt));
    if let Some(prompt) = system_prompt {
        if !prompt.is_empty() {
            wire_messages.push(ChatMessage::system(prompt).to_wire_json());
        }
    }
    wire_messages.extend(messages.iter().map(ChatMessage::to_wire_json));
    let wire_tools: Vec<Value> = tools.iter().map(ToolDefinition::to_wire_json).collect();
    let mut body = Map::new();
    body.insert("model".to_owned(), Value::String(options.model.clone()));
    body.insert("messages".to_owned(), Value::Array(wire_messages));
    body.insert("tools".to_owned(), Value::Array(wire_tools));
    body.insert("stream".to_owned(), Value::Bool(options.stream));
    body.insert(
        "stream_options".to_owned(),
        json!({"include_usage": true}),
    );
    body.insert(
        "tool_choice".to_owned(),
        options.tool_choice.to_wire_json(),
    );
    if let Some(temperature) = options.temperature {
        body.insert("temperature".to_owned(), json!(temperature));
    }
    if let Some(top_p) = options.top_p {
        body.insert("top_p".to_owned(), json!(top_p));
    }
    if let Some(max_tokens) = options.max_tokens {
        body.insert("max_tokens".to_owned(), json!(max_tokens));
    }
    if let Some(reasoning_effort) = &options.reasoning_effort {
        body.insert(
            "reasoning_effort".to_owned(),
            Value::String(reasoning_effort.clone()),
        );
    }
    Ok(Value::Object(body))
}

pub fn build_headers(
    endpoint: &EndpointConfig,
    session_header: Option<(&str, &str)>,
) -> Result<Vec<(String, String)>, AgentError> {
    endpoint.validate()?;
    let mut headers = Vec::new();
    if !endpoint.api_token.is_empty() {
        headers.push((
            "Authorization".to_owned(),
            format!("Bearer {}", endpoint.api_token),
        ));
    }
    headers.extend([
        ("Content-Type".to_owned(), "application/json".to_owned()),
        ("User-Agent".to_owned(), USER_AGENT.to_owned()),
    ]);
    if let Some((name, value)) = session_header {
        validate_header_name(name)?;
        validate_header_value(value)?;
        push_unique_header(&mut headers, name, value, "session")?;
    }
    for (name, value) in &endpoint.extra_headers {
        validate_header_name(name)?;
        validate_header_value(value)?;
        push_unique_header(&mut headers, name, value, "extra")?;
    }
    Ok(headers)
}

pub fn build_chat_request(input: ChatRequestInput<'_>) -> Result<ChatRequestSpec, AgentError> {
    let headers = build_headers(input.endpoint, input.session_header)?;
    let body = build_body(
        input.options,
        input.system_prompt,
        input.messages,
        input.tools,
    )?;
    Ok(ChatRequestSpec {
        url: join_url(&input.endpoint.base_url, CHAT_COMPLETIONS_PATH),
        headers,
        body,
    })
}

fn validate_header_name(name: &str) -> Result<(), AgentError> {
    if name.is_empty() || !name.bytes().all(is_header_name_byte) {
        return Err(AgentError::config("header name is invalid"));
    }
    Ok(())
}

fn is_header_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn validate_header_value(value: &str) -> Result<(), AgentError> {
    if value
        .chars()
        .any(|character| character == '\r' || character == '\n' || character == '\0')
    {
        return Err(AgentError::config("header value is invalid"));
    }
    Ok(())
}

fn push_unique_header(
    headers: &mut Vec<(String, String)>,
    name: &str,
    value: &str,
    kind: &str,
) -> Result<(), AgentError> {
    if headers
        .iter()
        .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
    {
        return Err(AgentError::config(format!(
            "{kind} header '{name}' duplicates an existing header"
        )));
    }
    headers.push((name.to_owned(), value.to_owned()));
    Ok(())
}
