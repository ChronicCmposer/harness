use std::fmt;
use std::sync::Arc;

use crate::config::TemplateOptions;
use crate::tokenizer::{TokenCounter, TokenizerError};
use crate::types::{ChatMessage, ToolDefinition};

#[derive(Debug, Clone, PartialEq)]
pub struct PromptInput {
    pub system_prompt: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolDefinition>,
    pub template: TemplateOptions,
}

impl PromptInput {
    pub fn new(messages: Vec<ChatMessage>) -> Self {
        Self {
            system_prompt: None,
            messages,
            tools: Vec::new(),
            template: TemplateOptions::default(),
        }
    }

    pub fn with_system_prompt(mut self, system_prompt: impl Into<String>) -> Self {
        self.system_prompt = Some(system_prompt.into());
        self
    }

    pub fn with_tools(mut self, tools: Vec<ToolDefinition>) -> Self {
        self.tools = tools;
        self
    }

    pub fn with_template_options(mut self, template: TemplateOptions) -> Self {
        self.template = template;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptError {
    UnsupportedOption {
        option: &'static str,
        message: String,
    },
    UnsupportedRole {
        index: usize,
        role: String,
    },
    UnsupportedMessage {
        index: usize,
        message: String,
    },
    MissingMessages,
    UnsupportedModel {
        model: String,
    },
    TemplateAsset {
        template: &'static str,
        message: String,
    },
    TemplateIntegrity {
        template: &'static str,
        expected: String,
        actual: String,
    },
    Tokenizer(TokenizerError),
}

impl PromptError {
    pub fn unsupported_option(option: &'static str, message: impl Into<String>) -> Self {
        Self::UnsupportedOption {
            option,
            message: message.into(),
        }
    }

    pub fn unsupported_role(index: usize, role: impl Into<String>) -> Self {
        Self::UnsupportedRole {
            index,
            role: role.into(),
        }
    }

    pub fn unsupported_message(index: usize, message: impl Into<String>) -> Self {
        Self::UnsupportedMessage {
            index,
            message: message.into(),
        }
    }

    pub fn unsupported_model(model: impl Into<String>) -> Self {
        Self::UnsupportedModel {
            model: model.into(),
        }
    }
}

impl fmt::Display for PromptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedOption { option, message } => {
                write!(formatter, "unsupported prompt option {option}: {message}")
            }
            Self::UnsupportedRole { index, role } => {
                write!(formatter, "message {index}: unsupported role {role}")
            }
            Self::UnsupportedMessage { index, message } => {
                write!(formatter, "message {index}: {message}")
            }
            Self::MissingMessages => formatter.write_str("prompt requires at least one message"),
            Self::UnsupportedModel { model } => {
                write!(formatter, "no exact prompt renderer available for model {model}")
            }
            Self::TemplateAsset { template, message } => {
                write!(formatter, "chat template asset {template} failed: {message}")
            }
            Self::TemplateIntegrity {
                template,
                expected,
                actual,
            } => write!(
                formatter,
                "chat template {template} sha256 mismatch: expected {expected}, got {actual}"
            ),
            Self::Tokenizer(error) => write!(formatter, "prompt tokenizer error: {error}"),
        }
    }
}

impl std::error::Error for PromptError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Tokenizer(error) => Some(error),
            _ => None,
        }
    }
}

impl From<TokenizerError> for PromptError {
    fn from(error: TokenizerError) -> Self {
        Self::Tokenizer(error)
    }
}

pub trait PromptRenderer: Send + Sync {
    fn render(&self, input: &PromptInput) -> Result<String, PromptError>;
}

pub trait PromptTokenCounter: Send + Sync {
    fn count_prompt_tokens(&self, input: &PromptInput) -> Result<usize, PromptError>;
}

#[derive(Clone)]
pub struct ExactPromptCounter {
    renderer: Arc<dyn PromptRenderer>,
    token_counter: Arc<dyn TokenCounter>,
}

impl ExactPromptCounter {
    pub fn new(renderer: Arc<dyn PromptRenderer>, token_counter: Arc<dyn TokenCounter>) -> Self {
        Self {
            renderer,
            token_counter,
        }
    }

    pub fn renderer(&self) -> &Arc<dyn PromptRenderer> {
        &self.renderer
    }

    pub fn token_counter(&self) -> &Arc<dyn TokenCounter> {
        &self.token_counter
    }

    pub fn render(&self, input: &PromptInput) -> Result<String, PromptError> {
        self.renderer.render(input)
    }

    pub fn count(&self, input: &PromptInput) -> Result<usize, PromptError> {
        let rendered = self.renderer.render(input)?;
        Ok(self.token_counter.count_tokens(&rendered))
    }
}

impl PromptTokenCounter for ExactPromptCounter {
    fn count_prompt_tokens(&self, input: &PromptInput) -> Result<usize, PromptError> {
        self.count(input)
    }
}

impl fmt::Debug for ExactPromptCounter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ExactPromptCounter")
            .finish_non_exhaustive()
    }
}
