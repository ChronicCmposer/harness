use std::fmt;
use std::sync::Arc;

use crate::budget::ContextBudget;
use crate::config::TemplateOptions;
use crate::error::AgentError;
use crate::history::{ConversationHistory, Turn};
use crate::prompt::{PromptError, PromptInput, PromptTokenCounter};
use crate::types::{ChatMessage, ContextPruning, ToolDefinition};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextError {
    InvalidBudget {
        field: &'static str,
        message: String,
    },
    EmptyHistory,
    IncompleteTurn {
        turn_index: usize,
    },
    PendingToolResults {
        turn_index: usize,
        pending: usize,
    },
    EmptyToolCallId {
        index: usize,
    },
    DuplicateToolCallId {
        tool_call_id: String,
    },
    AssistantAfterTerminalStep {
        turn_index: usize,
    },
    UnmatchedToolResult {
        tool_call_id: String,
    },
    DuplicateToolResult {
        tool_call_id: String,
    },
    MandatoryTurnOverflow {
        required_tokens: usize,
        available_tokens: usize,
    },
    InitialContextOverflow {
        required_tokens: usize,
        available_tokens: usize,
    },
    Prompt(PromptError),
}

impl ContextError {
    pub fn invalid_budget(field: &'static str, message: impl Into<String>) -> Self {
        Self::InvalidBudget {
            field,
            message: message.into(),
        }
    }
}

impl fmt::Display for ContextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBudget { field, message } => {
                write!(formatter, "invalid context budget field {field}: {message}")
            }
            Self::EmptyHistory => formatter.write_str("conversation history has no user turn"),
            Self::IncompleteTurn { turn_index } => {
                write!(
                    formatter,
                    "conversation turn {turn_index} has pending tool calls"
                )
            }
            Self::PendingToolResults {
                turn_index,
                pending,
            } => {
                write!(
                    formatter,
                    "conversation turn {turn_index} has {pending} pending tool calls"
                )
            }
            Self::EmptyToolCallId { index } => {
                write!(
                    formatter,
                    "assistant message tool call {index} has an empty id"
                )
            }
            Self::DuplicateToolCallId { tool_call_id } => {
                write!(
                    formatter,
                    "assistant message has duplicate tool call id {tool_call_id}"
                )
            }
            Self::AssistantAfterTerminalStep { turn_index } => {
                write!(
                    formatter,
                    "conversation turn {turn_index} already has a terminal assistant message"
                )
            }
            Self::UnmatchedToolResult { tool_call_id } => {
                write!(
                    formatter,
                    "tool result does not match a pending tool call: {tool_call_id}"
                )
            }
            Self::DuplicateToolResult { tool_call_id } => {
                write!(
                    formatter,
                    "tool result already recorded for tool call: {tool_call_id}"
                )
            }
            Self::MandatoryTurnOverflow {
                required_tokens,
                available_tokens,
            } => {
                write!(
                    formatter,
                    "latest conversation turn requires {required_tokens} prompt tokens but only {available_tokens} are available"
                )
            }
            Self::InitialContextOverflow {
                required_tokens,
                available_tokens,
            } => {
                write!(
                    formatter,
                    "initial context requires {required_tokens} prompt tokens but only {available_tokens} are available"
                )
            }
            Self::Prompt(error) => write!(formatter, "prompt accounting failed: {error}"),
        }
    }
}

impl std::error::Error for ContextError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Prompt(error) => Some(error),
            _ => None,
        }
    }
}

impl From<PromptError> for ContextError {
    fn from(error: PromptError) -> Self {
        Self::Prompt(error)
    }
}

impl From<ContextError> for AgentError {
    fn from(error: ContextError) -> Self {
        AgentError::Context {
            message: error.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RequestProjection {
    pub input: PromptInput,
    pub prompt_tokens: usize,
    pub available_prompt_tokens: usize,
    pub pruning: ContextPruning,
}

#[derive(Clone)]
pub struct ContextManager {
    budget: ContextBudget,
    prompt_counter: Arc<dyn PromptTokenCounter>,
}

impl fmt::Debug for ContextManager {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContextManager")
            .field("budget", &self.budget)
            .finish_non_exhaustive()
    }
}

impl ContextManager {
    pub fn new(
        budget: ContextBudget,
        prompt_counter: Arc<dyn PromptTokenCounter>,
    ) -> Result<Self, ContextError> {
        budget.validate()?;
        Ok(Self {
            budget,
            prompt_counter,
        })
    }

    pub fn budget(&self) -> &ContextBudget {
        &self.budget
    }

    pub fn project(
        &self,
        history: &ConversationHistory,
        system_prompt: Option<&str>,
        tools: &[ToolDefinition],
        template: &TemplateOptions,
    ) -> Result<RequestProjection, ContextError> {
        self.project_with_initial_context(history, system_prompt, None, tools, template)
    }

    pub fn project_with_initial_context(
        &self,
        history: &ConversationHistory,
        system_prompt: Option<&str>,
        initial_context: Option<&str>,
        tools: &[ToolDefinition],
        template: &TemplateOptions,
    ) -> Result<RequestProjection, ContextError> {
        let available_prompt_tokens = self.budget.available_prompt_tokens()?;
        let turns = history.turns();
        if let Some((turn_index, _)) = turns
            .iter()
            .enumerate()
            .find(|(_, turn)| !turn.is_complete())
        {
            return Err(ContextError::IncompleteTurn { turn_index });
        }
        if turns.is_empty() {
            return Err(ContextError::EmptyHistory);
        }
        let initial_context = initial_context.filter(|text| !text.is_empty());
        let mut full_prompt_tokens = 0usize;
        if let Some(context) = initial_context {
            let input = build_prompt_input(
                turns,
                system_prompt,
                Some(context),
                tools,
                template,
            );
            let prompt_tokens = self.prompt_counter.count_prompt_tokens(&input)?;
            full_prompt_tokens = prompt_tokens;
            if prompt_tokens <= available_prompt_tokens {
                return Ok(RequestProjection {
                    input,
                    prompt_tokens,
                    available_prompt_tokens,
                    pruning: ContextPruning::default(),
                });
            }
        }
        let mut required_tokens = 0usize;
        for start in 0..turns.len() {
            let input = build_prompt_input(&turns[start..], system_prompt, None, tools, template);
            let prompt_tokens = self.prompt_counter.count_prompt_tokens(&input)?;
            if start == 0 && initial_context.is_none() {
                full_prompt_tokens = prompt_tokens;
            }
            if prompt_tokens <= available_prompt_tokens {
                let pruning = ContextPruning {
                    omitted_turns: start,
                    omitted_tokens: full_prompt_tokens.saturating_sub(prompt_tokens),
                };
                return Ok(RequestProjection {
                    input,
                    prompt_tokens,
                    available_prompt_tokens,
                    pruning,
                });
            }
            required_tokens = prompt_tokens;
        }
        Err(ContextError::MandatoryTurnOverflow {
            required_tokens,
            available_tokens: available_prompt_tokens,
        })
    }

    pub fn validate_initial_context(
        &self,
        system_prompt: Option<&str>,
        initial_context: Option<&str>,
        tools: &[ToolDefinition],
        template: &TemplateOptions,
    ) -> Result<(), ContextError> {
        let Some(context) = initial_context.filter(|text| !text.is_empty()) else {
            return Ok(());
        };
        let available_prompt_tokens = self.budget.available_prompt_tokens()?;
        let input = PromptInput {
            system_prompt: system_prompt.map(str::to_owned),
            messages: vec![ChatMessage::user(context)],
            tools: tools.to_vec(),
            template: template.clone(),
        };
        let required_tokens = self.prompt_counter.count_prompt_tokens(&input)?;
        if required_tokens > available_prompt_tokens {
            return Err(ContextError::InitialContextOverflow {
                required_tokens,
                available_tokens: available_prompt_tokens,
            });
        }
        Ok(())
    }
}

fn build_prompt_input(
    turns: &[Turn],
    system_prompt: Option<&str>,
    initial_context: Option<&str>,
    tools: &[ToolDefinition],
    template: &TemplateOptions,
) -> PromptInput {
    let mut messages = Vec::new();
    if let Some(context) = initial_context {
        messages.push(ChatMessage::user(context));
    }
    for turn in turns {
        messages.extend(turn.messages());
    }
    PromptInput {
        system_prompt: system_prompt.map(str::to_owned),
        messages,
        tools: tools.to_vec(),
        template: template.clone(),
    }
}
