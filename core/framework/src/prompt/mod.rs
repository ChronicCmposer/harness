pub mod deepseek;
pub mod minicpm;
mod serialize;
mod sha256;
mod types;

use std::sync::Arc;

use crate::tokenizer::{ModelFamily, infer_model_family, token_counter_for_family};

pub use deepseek::{
    DEEPSEEK_CHAT_TEMPLATE_SHA256, DeepSeekRenderer, DeepSeekTemplateOptions,
    DeepSeekThinkingMode, verify_deepseek_template,
};
pub use minicpm::{
    MINICPM_CHAT_TEMPLATE_SHA256, MiniCpmRenderer, MiniCpmTemplateOptions, verify_minicpm_template,
};
pub use types::{ExactPromptCounter, PromptError, PromptInput, PromptRenderer, PromptTokenCounter};

pub fn prompt_renderer_for_family(
    family: ModelFamily,
) -> Result<Arc<dyn PromptRenderer>, PromptError> {
    match family {
        ModelFamily::MiniCPM5_2B => Ok(Arc::new(MiniCpmRenderer::new()?)),
        ModelFamily::DeepSeekV41Flash => Ok(Arc::new(DeepSeekRenderer::new()?)),
    }
}

pub fn prompt_renderer_for_model(
    model: &str,
) -> Result<Option<Arc<dyn PromptRenderer>>, PromptError> {
    match infer_model_family(model) {
        Some(family) => prompt_renderer_for_family(family).map(Some),
        None => Ok(None),
    }
}

pub fn exact_prompt_counter_for_family(
    family: ModelFamily,
) -> Result<Arc<dyn PromptTokenCounter>, PromptError> {
    let renderer = prompt_renderer_for_family(family)?;
    let token_counter = token_counter_for_family(family)?;
    Ok(Arc::new(ExactPromptCounter::new(renderer, token_counter)))
}

pub fn exact_prompt_counter_for_model(
    model: &str,
) -> Result<Option<Arc<dyn PromptTokenCounter>>, PromptError> {
    match infer_model_family(model) {
        Some(family) => exact_prompt_counter_for_family(family).map(Some),
        None => Ok(None),
    }
}

pub fn minicpm_prompt_renderer() -> Result<MiniCpmRenderer, PromptError> {
    MiniCpmRenderer::new()
}

pub fn minicpm_exact_prompt_counter() -> Result<ExactPromptCounter, PromptError> {
    let renderer = Arc::new(MiniCpmRenderer::new()?);
    let token_counter = token_counter_for_family(ModelFamily::MiniCPM5_2B)?;
    Ok(ExactPromptCounter::new(renderer, token_counter))
}

pub fn deepseek_prompt_renderer() -> Result<DeepSeekRenderer, PromptError> {
    DeepSeekRenderer::new()
}

pub fn deepseek_exact_prompt_counter() -> Result<ExactPromptCounter, PromptError> {
    let renderer = Arc::new(DeepSeekRenderer::new()?);
    let token_counter = token_counter_for_family(ModelFamily::DeepSeekV41Flash)?;
    Ok(ExactPromptCounter::new(renderer, token_counter))
}
