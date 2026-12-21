use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::error::AgentError;
use crate::observer::Observer;
use crate::types::{AssistantMessage, FunctionCall, ToolCall, TurnMetadata, TurnOutcome, UsageMetadata};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseEvent {
    Data {
        event: Option<String>,
        data: String,
    },
    Done,
}

#[derive(Debug, Default)]
pub struct SseParser {
    line_buffer: Vec<u8>,
    line_number: usize,
    event_name: Option<String>,
    data: String,
    has_data: bool,
    done_seen: bool,
    event_count: usize,
    finished: bool,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed_bytes(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, AgentError> {
        if self.finished {
            return Err(protocol_error("SSE parser already finished"));
        }
        self.line_buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(position) = self.line_buffer.iter().position(|byte| *byte == b'\n') {
            let mut raw_line: Vec<u8> = self.line_buffer.drain(..=position).collect();
            raw_line.pop();
            if raw_line.last() == Some(&b'\r') {
                raw_line.pop();
            }
            if let Some(event) = self.process_line(&raw_line)? {
                events.push(event);
            }
        }
        Ok(events)
    }

    pub fn finish(&mut self) -> Result<(), AgentError> {
        if self.finished {
            return Err(protocol_error("SSE parser already finished"));
        }
        self.finished = true;
        if !self.line_buffer.is_empty() {
            return Err(protocol_error(format!(
                "truncated SSE line at EOF after line {} ({} trailing bytes)",
                self.line_number,
                self.line_buffer.len()
            )));
        }
        if self.has_data {
            return Err(protocol_error(format!(
                "truncated SSE event at EOF after line {}: missing terminating blank line",
                self.line_number
            )));
        }
        if !self.done_seen {
            return Err(protocol_error(format!(
                "SSE stream ended without [DONE] after {} events",
                self.event_count
            )));
        }
        Ok(())
    }

    pub fn done_seen(&self) -> bool {
        self.done_seen
    }

    fn process_line(&mut self, raw_line: &[u8]) -> Result<Option<SseEvent>, AgentError> {
        self.line_number += 1;
        let line = std::str::from_utf8(raw_line).map_err(|error| {
            protocol_error(format!(
                "invalid UTF-8 in SSE line {}: {error}",
                self.line_number
            ))
        })?;
        if line.is_empty() {
            return self.dispatch_event();
        }
        if line.starts_with(':') {
            return Ok(None);
        }
        let (field, value) = match line.find(':') {
            Some(index) => {
                let rest = &line[index + 1..];
                (&line[..index], rest.strip_prefix(' ').unwrap_or(rest))
            }
            None => (line, ""),
        };
        match field {
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "event" => {
                self.event_name = if value.is_empty() {
                    None
                } else {
                    Some(value.to_owned())
                };
            }
            _ => {}
        }
        Ok(None)
    }

    fn dispatch_event(&mut self) -> Result<Option<SseEvent>, AgentError> {
        let event_name = self.event_name.take();
        let has_data = std::mem::replace(&mut self.has_data, false);
        let data = std::mem::take(&mut self.data);
        if !has_data || data.is_empty() {
            return Ok(None);
        }
        if data.trim() == "[DONE]" {
            if self.done_seen {
                return Err(protocol_error(format!(
                    "duplicate [DONE] in SSE stream at line {}",
                    self.line_number
                )));
            }
            self.done_seen = true;
            return Ok(Some(SseEvent::Done));
        }
        if self.done_seen {
            return Err(protocol_error(format!(
                "SSE event after [DONE] at line {}",
                self.line_number
            )));
        }
        self.event_count += 1;
        Ok(Some(SseEvent::Data {
            event: event_name,
            data,
        }))
    }
}

#[derive(Debug, Default)]
struct ToolCallBuilder {
    id: String,
    kind: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Default)]
pub struct StreamAssembler {
    parser: SseParser,
    content: String,
    reasoning_content: String,
    tool_builders: BTreeMap<usize, ToolCallBuilder>,
    response_id: Option<String>,
    model: Option<String>,
    finish_reason: Option<String>,
    usage: Option<UsageMetadata>,
    processed_events: usize,
    finished: bool,
}

impl StreamAssembler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed_bytes(
        &mut self,
        chunk: &[u8],
        observer: &mut dyn Observer,
    ) -> Result<(), AgentError> {
        if self.finished {
            return Err(protocol_error("stream assembler already finished"));
        }
        let events = self.parser.feed_bytes(chunk)?;
        for event in events {
            if let SseEvent::Data { data, .. } = event {
                self.process_payload(&data, observer)?;
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<TurnOutcome, AgentError> {
        if self.finished {
            return Err(protocol_error("stream assembler already finished"));
        }
        self.parser.finish()?;
        self.finished = true;
        let message = self.build_message()?;
        let metadata = TurnMetadata {
            response_id: self.response_id.clone(),
            model: self.model.clone(),
            finish_reason: self.finish_reason.clone(),
            usage: self.usage.clone().unwrap_or_default(),
            ..TurnMetadata::default()
        };
        Ok(TurnOutcome { message, metadata })
    }

    fn process_payload(
        &mut self,
        data: &str,
        observer: &mut dyn Observer,
    ) -> Result<(), AgentError> {
        self.processed_events += 1;
        let event_index = self.processed_events;
        let value: Value = serde_json::from_str(data).map_err(|error| {
            protocol_error(format!(
                "invalid JSON in SSE event {event_index}: {error}"
            ))
        })?;
        let object = value.as_object().ok_or_else(|| {
            protocol_error(format!(
                "SSE event {event_index} JSON must be an object"
            ))
        })?;
        if let Some(id) = optional_string(object, "id", event_index)? {
            if !id.is_empty() {
                self.response_id = Some(id.to_owned());
            }
        }
        if let Some(model) = optional_string(object, "model", event_index)? {
            if !model.is_empty() {
                self.model = Some(model.to_owned());
            }
        }
        if let Some(usage_value) = object.get("usage") {
            if !usage_value.is_null() {
                let usage_object = usage_value.as_object().ok_or_else(|| {
                    protocol_error(format!(
                        "SSE event {event_index} field 'usage' must be an object"
                    ))
                })?;
                self.usage = Some(parse_usage(usage_object));
            }
        }
        let choices = match object.get("choices") {
            None | Some(Value::Null) => return Ok(()),
            Some(Value::Array(choices)) => choices,
            Some(_) => {
                return Err(protocol_error(format!(
                    "SSE event {event_index} field 'choices' must be an array"
                )));
            }
        };
        let Some(choice_value) = choices.first() else {
            return Ok(());
        };
        let choice = choice_value.as_object().ok_or_else(|| {
            protocol_error(format!(
                "SSE event {event_index} choice must be an object"
            ))
        })?;
        if let Some(delta_value) = choice.get("delta") {
            if !delta_value.is_null() {
                let delta = delta_value.as_object().ok_or_else(|| {
                    protocol_error(format!(
                        "SSE event {event_index} delta must be an object"
                    ))
                })?;
                self.process_delta(delta, event_index, observer)?;
            }
        }
        if let Some(finish_reason) = optional_string(choice, "finish_reason", event_index)? {
            if !finish_reason.is_empty() {
                self.finish_reason = Some(finish_reason.to_owned());
            }
        }
        Ok(())
    }

    fn process_delta(
        &mut self,
        delta: &Map<String, Value>,
        event_index: usize,
        observer: &mut dyn Observer,
    ) -> Result<(), AgentError> {
        if let Some(content) = optional_string(delta, "content", event_index)? {
            if !content.is_empty() {
                self.content.push_str(content);
                observer.on_text_delta(content);
            }
        }
        if let Some(reasoning) = optional_string(delta, "reasoning_content", event_index)? {
            if !reasoning.is_empty() {
                self.reasoning_content.push_str(reasoning);
                observer.on_reasoning_delta(reasoning);
            }
        }
        if let Some(tool_calls_value) = delta.get("tool_calls") {
            if !tool_calls_value.is_null() {
                let fragments = tool_calls_value.as_array().ok_or_else(|| {
                    protocol_error(format!(
                        "SSE event {event_index} delta.tool_calls must be an array"
                    ))
                })?;
                for fragment in fragments {
                    self.process_tool_call_fragment(fragment, event_index)?;
                }
            }
        }
        Ok(())
    }

    fn process_tool_call_fragment(
        &mut self,
        fragment: &Value,
        event_index: usize,
    ) -> Result<(), AgentError> {
        let object = fragment.as_object().ok_or_else(|| {
            protocol_error(format!(
                "SSE event {event_index} tool call delta must be an object"
            ))
        })?;
        let index_value = object.get("index").ok_or_else(|| {
            protocol_error(format!(
                "SSE event {event_index} tool call delta missing index"
            ))
        })?;
        let index = parse_index(index_value).ok_or_else(|| {
            protocol_error(format!(
                "SSE event {event_index} tool call delta index must be a non-negative integer"
            ))
        })?;
        let id = optional_string(object, "id", event_index)?;
        let kind = optional_string(object, "type", event_index)?;
        let (name, arguments) = match object.get("function") {
            None | Some(Value::Null) => (None, None),
            Some(Value::Object(function)) => (
                optional_string(function, "name", event_index)?,
                optional_string(function, "arguments", event_index)?,
            ),
            Some(_) => {
                return Err(protocol_error(format!(
                    "SSE event {event_index} tool call function must be an object"
                )));
            }
        };
        let builder = self.tool_builders.entry(index).or_default();
        if let Some(id) = id {
            if !id.is_empty() {
                if builder.id.is_empty() {
                    builder.id = id.to_owned();
                } else if builder.id != id {
                    return Err(protocol_error(format!(
                        "SSE event {event_index} tool call index {index} changed id from {} to {}",
                        builder.id, id
                    )));
                }
            }
        }
        if let Some(kind) = kind {
            if !kind.is_empty() {
                builder.kind = kind.to_owned();
            }
        }
        if let Some(name) = name {
            builder.name.push_str(name);
        }
        if let Some(arguments) = arguments {
            builder.arguments.push_str(arguments);
        }
        Ok(())
    }

    fn build_message(&self) -> Result<AssistantMessage, AgentError> {
        let mut tool_calls = Vec::with_capacity(self.tool_builders.len());
        let mut seen_ids: Vec<&str> = Vec::with_capacity(self.tool_builders.len());
        for (index, builder) in &self.tool_builders {
            if builder.id.is_empty() {
                return Err(protocol_error(format!(
                    "tool call index {index} is missing an id"
                )));
            }
            if builder.name.is_empty() {
                return Err(protocol_error(format!(
                    "tool call index {index} is missing a function name"
                )));
            }
            if seen_ids.contains(&builder.id.as_str()) {
                return Err(protocol_error(format!(
                    "duplicate tool call id {}",
                    builder.id
                )));
            }
            seen_ids.push(&builder.id);
            let kind = if builder.kind.is_empty() {
                "function"
            } else {
                builder.kind.as_str()
            };
            tool_calls.push(ToolCall {
                id: builder.id.clone(),
                kind: kind.to_owned(),
                function: FunctionCall::new(builder.name.clone(), builder.arguments.clone()),
            });
        }
        let reasoning_content = if self.reasoning_content.is_empty() {
            None
        } else {
            Some(self.reasoning_content.clone())
        };
        Ok(AssistantMessage {
            content: self.content.clone(),
            reasoning_content,
            tool_calls,
        })
    }
}

fn protocol_error(message: impl Into<String>) -> AgentError {
    AgentError::protocol(message)
}

fn optional_string<'a>(
    object: &'a Map<String, Value>,
    field: &str,
    event_index: usize,
) -> Result<Option<&'a str>, AgentError> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        Some(_) => Err(protocol_error(format!(
            "SSE event {event_index} field '{field}' must be a string"
        ))),
    }
}

fn parse_index(value: &Value) -> Option<usize> {
    match value {
        Value::Number(number) => number
            .as_u64()
            .and_then(|number| usize::try_from(number).ok()),
        Value::String(text) => text.trim().parse::<usize>().ok(),
        _ => None,
    }
}

fn parse_usage(object: &Map<String, Value>) -> UsageMetadata {
    let prompt_tokens = value_u64(object.get("prompt_tokens")).unwrap_or(0);
    let completion_tokens = value_u64(object.get("completion_tokens")).unwrap_or(0);
    let total_tokens = value_u64(object.get("total_tokens")).unwrap_or(0);
    let cached_tokens = object
        .get("prompt_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .and_then(|value| value_u64(Some(value)))
        .or_else(|| value_u64(object.get("prompt_cache_hit_tokens")))
        .or_else(|| value_u64(object.get("cached_tokens")))
        .or_else(|| value_u64(object.get("cache_read_input_tokens")))
        .unwrap_or(0);
    let cache_write_tokens = object
        .get("prompt_tokens_details")
        .and_then(|details| details.get("cache_write_tokens"))
        .and_then(|value| value_u64(Some(value)))
        .or_else(|| value_u64(object.get("cache_created_input_tokens")))
        .unwrap_or(0);
    let reasoning_tokens = object
        .get("completion_tokens_details")
        .and_then(|details| details.get("reasoning_tokens"))
        .and_then(|value| value_u64(Some(value)))
        .unwrap_or(0);
    let cost = value_f64(object.get("cost"));
    UsageMetadata {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cached_tokens,
        cache_write_tokens,
        reasoning_tokens,
        cost,
    }
}

fn value_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number
            .as_u64()
            .or_else(|| number.as_f64().filter(|inner| *inner >= 0.0).map(|inner| inner as u64)),
        Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn value_f64(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}
