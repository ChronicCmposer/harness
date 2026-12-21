use crate::context::ContextError;

pub const DEFAULT_SAFETY_MARGIN_TOKENS: usize = 64;
pub const DEFAULT_MAX_TOOL_OUTPUT_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextBudget {
    pub context_window_tokens: usize,
    pub reserved_output_tokens: usize,
    pub safety_margin_tokens: usize,
    pub max_tool_output_bytes: usize,
}

impl ContextBudget {
    pub fn new(context_window_tokens: usize, reserved_output_tokens: usize) -> Self {
        Self {
            context_window_tokens,
            reserved_output_tokens,
            safety_margin_tokens: DEFAULT_SAFETY_MARGIN_TOKENS,
            max_tool_output_bytes: DEFAULT_MAX_TOOL_OUTPUT_BYTES,
        }
    }

    pub fn with_safety_margin_tokens(mut self, safety_margin_tokens: usize) -> Self {
        self.safety_margin_tokens = safety_margin_tokens;
        self
    }

    pub fn with_max_tool_output_bytes(mut self, max_tool_output_bytes: usize) -> Self {
        self.max_tool_output_bytes = max_tool_output_bytes;
        self
    }

    pub fn validate(&self) -> Result<(), ContextError> {
        if self.context_window_tokens == 0 {
            return Err(ContextError::invalid_budget(
                "context_window_tokens",
                "must be greater than zero",
            ));
        }
        if self.reserved_output_tokens == 0 {
            return Err(ContextError::invalid_budget(
                "reserved_output_tokens",
                "must be greater than zero",
            ));
        }
        if self.max_tool_output_bytes == 0 {
            return Err(ContextError::invalid_budget(
                "max_tool_output_bytes",
                "must be greater than zero",
            ));
        }
        let reserved_and_margin = self
            .reserved_output_tokens
            .checked_add(self.safety_margin_tokens)
            .ok_or_else(|| {
                ContextError::invalid_budget(
                    "safety_margin_tokens",
                    "reserved_output_tokens plus safety_margin_tokens overflows",
                )
            })?;
        if reserved_and_margin >= self.context_window_tokens {
            return Err(ContextError::invalid_budget(
                "context_window_tokens",
                "must exceed reserved_output_tokens plus safety_margin_tokens",
            ));
        }
        Ok(())
    }

    pub fn available_prompt_tokens(&self) -> Result<usize, ContextError> {
        self.validate()?;
        Ok(self.context_window_tokens - self.reserved_output_tokens - self.safety_margin_tokens)
    }
}
