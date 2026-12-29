use crate::budget::DEFAULT_MAX_TOOL_OUTPUT_BYTES;
use crate::context::ContextError;
use crate::types::{AssistantMessage, ChatMessage, SyntheticEvent};

pub const TOOL_OUTPUT_ELISION_MARKER: &str = "\n...<truncated>...\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResultEntry {
    pub tool_call_id: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStep {
    assistant: AssistantMessage,
    tool_results: Vec<ToolResultEntry>,
}

impl TurnStep {
    pub fn assistant(&self) -> &AssistantMessage {
        &self.assistant
    }

    pub fn tool_results(&self) -> &[ToolResultEntry] {
        &self.tool_results
    }

    pub fn is_complete(&self) -> bool {
        self.pending_count() == 0
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        let mut messages = Vec::with_capacity(1 + self.tool_results.len());
        messages.push(ChatMessage::from_assistant(&self.assistant));
        for result in &self.tool_results {
            messages.push(ChatMessage::tool(
                result.tool_call_id.clone(),
                result.content.clone(),
            ));
        }
        messages
    }

    fn pending_count(&self) -> usize {
        self.assistant
            .tool_calls
            .iter()
            .filter(|call| {
                !self
                    .tool_results
                    .iter()
                    .any(|result| result.tool_call_id == call.id)
            })
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TurnInput {
    User(String),
    Synthetic(SyntheticEvent),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TurnInjection {
    after_steps: usize,
    event: SyntheticEvent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    input: TurnInput,
    steps: Vec<TurnStep>,
    injections: Vec<TurnInjection>,
}

impl Turn {
    pub fn user_content(&self) -> &str {
        match &self.input {
            TurnInput::User(content) => content,
            TurnInput::Synthetic(event) => event.text(),
        }
    }

    pub fn origin(&self) -> &'static str {
        match &self.input {
            TurnInput::User(_) => "user",
            TurnInput::Synthetic(event) => event.origin(),
        }
    }

    pub fn synthetic_event(&self) -> Option<&SyntheticEvent> {
        match &self.input {
            TurnInput::User(_) => None,
            TurnInput::Synthetic(event) => Some(event),
        }
    }

    pub fn is_synthetic(&self) -> bool {
        matches!(self.input, TurnInput::Synthetic(_))
    }

    pub fn user_message(&self) -> ChatMessage {
        match &self.input {
            TurnInput::User(content) => ChatMessage::user(content.clone()),
            TurnInput::Synthetic(event) => ChatMessage::synthetic_event(event.clone()),
        }
    }

    pub fn steps(&self) -> &[TurnStep] {
        &self.steps
    }

    pub fn is_complete(&self) -> bool {
        self.steps.iter().all(TurnStep::is_complete)
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        let mut messages = vec![self.user_message()];
        for step_index in 0..=self.steps.len() {
            for injection in &self.injections {
                if injection.after_steps == step_index {
                    messages.push(ChatMessage::synthetic_event(injection.event.clone()));
                }
            }
            if let Some(step) = self.steps.get(step_index) {
                messages.extend(step.messages());
            }
        }
        messages
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationHistory {
    turns: Vec<Turn>,
    max_tool_output_bytes: usize,
}

impl Default for ConversationHistory {
    fn default() -> Self {
        Self {
            turns: Vec::new(),
            max_tool_output_bytes: DEFAULT_MAX_TOOL_OUTPUT_BYTES,
        }
    }
}

impl ConversationHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_max_tool_output_bytes(max_tool_output_bytes: usize) -> Result<Self, ContextError> {
        if max_tool_output_bytes == 0 {
            return Err(ContextError::invalid_budget(
                "max_tool_output_bytes",
                "must be greater than zero",
            ));
        }
        Ok(Self {
            turns: Vec::new(),
            max_tool_output_bytes,
        })
    }

    pub fn max_tool_output_bytes(&self) -> usize {
        self.max_tool_output_bytes
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    pub fn turn_count(&self) -> usize {
        self.turns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }

    pub fn last_turn(&self) -> Option<&Turn> {
        self.turns.last()
    }

    pub fn messages(&self) -> Vec<ChatMessage> {
        let mut messages = Vec::new();
        for turn in &self.turns {
            messages.extend(turn.messages());
        }
        messages
    }

    pub fn append_user(&mut self, content: impl Into<String>) -> Result<(), ContextError> {
        self.append_input(TurnInput::User(content.into()))
    }

    pub fn append_synthetic(&mut self, event: SyntheticEvent) -> Result<(), ContextError> {
        self.append_input(TurnInput::Synthetic(event))
    }

    pub fn inject_synthetic(&mut self, event: SyntheticEvent) -> Result<(), ContextError> {
        let turn_index = self.turns.len().checked_sub(1).ok_or(ContextError::EmptyHistory)?;
        let pending = last_pending_count(&self.turns[turn_index]);
        if pending > 0 {
            return Err(ContextError::PendingToolResults {
                turn_index,
                pending,
            });
        }
        let turn = &mut self.turns[turn_index];
        let after_steps = turn.steps.len();
        turn.injections.push(TurnInjection {
            after_steps,
            event,
        });
        Ok(())
    }

    fn append_input(&mut self, input: TurnInput) -> Result<(), ContextError> {
        if let Some(turn) = self.turns.last() {
            let pending = last_pending_count(turn);
            if pending > 0 {
                return Err(ContextError::PendingToolResults {
                    turn_index: self.turns.len() - 1,
                    pending,
                });
            }
        }
        self.turns.push(Turn {
            input,
            steps: Vec::new(),
            injections: Vec::new(),
        });
        Ok(())
    }

    pub fn append_assistant(&mut self, message: &AssistantMessage) -> Result<(), ContextError> {
        let Some(turn_index) = self.turns.len().checked_sub(1) else {
            return Err(ContextError::EmptyHistory);
        };
        for (index, call) in message.tool_calls.iter().enumerate() {
            if call.id.is_empty() {
                return Err(ContextError::EmptyToolCallId { index });
            }
            let duplicate = message.tool_calls[..index]
                .iter()
                .any(|earlier| earlier.id == call.id);
            if duplicate {
                return Err(ContextError::DuplicateToolCallId {
                    tool_call_id: call.id.clone(),
                });
            }
        }
        let turn = &mut self.turns[turn_index];
        if let Some(step) = turn.steps.last() {
            let pending = step.pending_count();
            if pending > 0 {
                return Err(ContextError::PendingToolResults {
                    turn_index,
                    pending,
                });
            }
            if step.assistant.tool_calls.is_empty() {
                return Err(ContextError::AssistantAfterTerminalStep { turn_index });
            }
        }
        turn.steps.push(TurnStep {
            assistant: normalize_assistant_arguments(message),
            tool_results: Vec::new(),
        });
        Ok(())
    }

    pub fn append_tool_result(
        &mut self,
        tool_call_id: impl Into<String>,
        content: impl Into<String>,
    ) -> Result<String, ContextError> {
        let tool_call_id = tool_call_id.into();
        let Some(turn_index) = self.turns.len().checked_sub(1) else {
            return Err(ContextError::UnmatchedToolResult { tool_call_id });
        };
        let turn = &mut self.turns[turn_index];
        let Some(step) = turn.steps.last_mut() else {
            return Err(ContextError::UnmatchedToolResult { tool_call_id });
        };
        let call_index = step
            .assistant
            .tool_calls
            .iter()
            .position(|call| call.id == tool_call_id)
            .ok_or_else(|| ContextError::UnmatchedToolResult {
                tool_call_id: tool_call_id.clone(),
            })?;
        if step
            .tool_results
            .iter()
            .any(|result| result.tool_call_id == tool_call_id)
        {
            return Err(ContextError::DuplicateToolResult { tool_call_id });
        }
        let content = content.into();
        let capped = cap_tool_output(&content, self.max_tool_output_bytes);
        let insert_at = step
            .tool_results
            .iter()
            .position(|result| {
                step.assistant
                    .tool_calls
                    .iter()
                    .position(|call| call.id == result.tool_call_id)
                    .is_some_and(|existing_index| existing_index > call_index)
            })
            .unwrap_or(step.tool_results.len());
        step.tool_results.insert(
            insert_at,
            ToolResultEntry {
                tool_call_id,
                content: capped.clone(),
            },
        );
        Ok(capped)
    }
}

fn normalize_assistant_arguments(message: &AssistantMessage) -> AssistantMessage {
    let mut normalized = message.clone();
    for call in &mut normalized.tool_calls {
        call.function.arguments = normalize_tool_arguments(&call.function.arguments);
    }
    normalized
}

fn normalize_tool_arguments(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "{}".to_owned();
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(serde_json::Value::Object(_)) => raw.to_owned(),
        _ => "{}".to_owned(),
    }
}

fn last_pending_count(turn: &Turn) -> usize {
    turn.steps
        .last()
        .map_or(0, |step| step.pending_count())
}

pub fn cap_tool_output(content: &str, max_bytes: usize) -> String {
    if content.len() <= max_bytes {
        return content.to_owned();
    }
    if max_bytes == 0 {
        return String::new();
    }
    if max_bytes <= TOOL_OUTPUT_ELISION_MARKER.len() {
        let end = floor_char_boundary(TOOL_OUTPUT_ELISION_MARKER, max_bytes);
        return TOOL_OUTPUT_ELISION_MARKER[..end].to_owned();
    }
    let payload_budget = max_bytes - TOOL_OUTPUT_ELISION_MARKER.len();
    let head_budget = payload_budget / 2;
    let tail_budget = payload_budget - head_budget;
    let head_end = floor_char_boundary(content, head_budget);
    let tail_start = ceil_char_boundary(content, content.len() - tail_budget);
    let mut output = String::with_capacity(
        head_end + TOOL_OUTPUT_ELISION_MARKER.len() + content.len() - tail_start,
    );
    output.push_str(&content[..head_end]);
    output.push_str(TOOL_OUTPUT_ELISION_MARKER);
    output.push_str(&content[tail_start..]);
    output
}

fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}
