use std::fmt;
use std::sync::Arc;

use crate::tokenizer::assets::{deepseek_tokenizer, minicpm_tokenizer};
use crate::tokenizer::engine::{Tokenizer, TokenizerError};

pub const DEEPSEEK_V41_FLASH_ALIASES: &[&str] = &[
    "deepseek-v4.1-flash",
    "deepseek-v4.1-flash-fast",
    "deepseek-v4.1",
    "deepseek-v4",
];

pub const MINICPM5_2B_ALIASES: &[&str] = &[
    "minicpm5-2b",
    "minicpm-5-2b",
    "minicpm5",
    "minicpm-5",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelFamily {
    DeepSeekV41Flash,
    MiniCPM5_2B,
}

pub trait TokenCounter: Send + Sync {
    fn count_tokens(&self, text: &str) -> usize;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ConservativeCounter;

impl ConservativeCounter {
    pub fn new() -> Self {
        Self
    }
}

impl TokenCounter for ConservativeCounter {
    fn count_tokens(&self, text: &str) -> usize {
        text.len()
    }
}

pub struct TokenizerCounter {
    tokenizer: Arc<Tokenizer>,
}

impl TokenizerCounter {
    pub fn new(tokenizer: Arc<Tokenizer>) -> Self {
        Self { tokenizer }
    }

    pub fn tokenizer(&self) -> &Arc<Tokenizer> {
        &self.tokenizer
    }
}

impl TokenCounter for TokenizerCounter {
    fn count_tokens(&self, text: &str) -> usize {
        self.tokenizer.token_count(text, false)
    }
}

pub fn normalize_model_name(model: &str) -> String {
    let normalized = model.trim().to_lowercase();
    let basename = normalized
        .rsplit(|character| character == '/' || character == ':')
        .find(|part| !part.trim().is_empty())
        .unwrap_or("")
        .trim();
    basename.replace('_', "-")
}

pub fn infer_model_family(model: &str) -> Option<ModelFamily> {
    let normalized = normalize_model_name(model);
    if DEEPSEEK_V41_FLASH_ALIASES.contains(&normalized.as_str()) {
        Some(ModelFamily::DeepSeekV41Flash)
    } else if MINICPM5_2B_ALIASES.contains(&normalized.as_str()) {
        Some(ModelFamily::MiniCPM5_2B)
    } else {
        None
    }
}

pub fn token_counter_for_family(
    family: ModelFamily,
) -> Result<Arc<dyn TokenCounter>, TokenizerError> {
    match family {
        ModelFamily::DeepSeekV41Flash => Ok(Arc::new(TokenizerCounter::new(deepseek_tokenizer()?))),
        ModelFamily::MiniCPM5_2B => Ok(Arc::new(TokenizerCounter::new(minicpm_tokenizer()?))),
    }
}

pub fn token_counter_for_model(model: &str) -> Result<Arc<dyn TokenCounter>, TokenizerError> {
    match infer_model_family(model) {
        Some(family) => token_counter_for_family(family),
        None => Ok(Arc::new(ConservativeCounter)),
    }
}

#[derive(Clone, Default)]
pub struct TokenCounterConfig {
    pub custom_override: Option<Arc<dyn TokenCounter>>,
}

impl TokenCounterConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_custom_override(counter: Arc<dyn TokenCounter>) -> Self {
        Self {
            custom_override: Some(counter),
        }
    }

    pub fn resolve(&self, model: &str) -> Result<Arc<dyn TokenCounter>, TokenizerError> {
        if let Some(counter) = &self.custom_override {
            return Ok(Arc::clone(counter));
        }
        token_counter_for_model(model)
    }
}

impl fmt::Debug for TokenCounterConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TokenCounterConfig")
            .field(
                "custom_override",
                &self.custom_override.as_ref().map(|_| "<custom>"),
            )
            .finish()
    }
}
