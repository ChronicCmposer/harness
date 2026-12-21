use std::sync::{Arc, OnceLock};

use crate::tokenizer::engine::{Tokenizer, TokenizerError, decompress_bytes};

const DEEPSEEK_TOKENIZER_DEFLATE: &[u8] =
    include_bytes!(env!("FRAMEWORK_DEEPSEEK_TOKENIZER_DEFLATE"));
const DEEPSEEK_CHAT_TEMPLATE_DEFLATE: &[u8] =
    include_bytes!(env!("FRAMEWORK_DEEPSEEK_CHAT_TEMPLATE_DEFLATE"));
const MINICPM_TOKENIZER_DEFLATE: &[u8] =
    include_bytes!(env!("FRAMEWORK_MINICPM_TOKENIZER_DEFLATE"));
const MINICPM_CHAT_TEMPLATE_DEFLATE: &[u8] =
    include_bytes!(env!("FRAMEWORK_MINICPM_CHAT_TEMPLATE_DEFLATE"));

static DEEPSEEK_TOKENIZER: OnceLock<Result<Arc<Tokenizer>, TokenizerError>> = OnceLock::new();
static MINICPM_TOKENIZER: OnceLock<Result<Arc<Tokenizer>, TokenizerError>> = OnceLock::new();
static DEEPSEEK_CHAT_TEMPLATE: OnceLock<Result<Vec<u8>, TokenizerError>> = OnceLock::new();
static MINICPM_CHAT_TEMPLATE: OnceLock<Result<Vec<u8>, TokenizerError>> = OnceLock::new();

pub fn deepseek_tokenizer() -> Result<Arc<Tokenizer>, TokenizerError> {
    load_tokenizer(
        &DEEPSEEK_TOKENIZER,
        DEEPSEEK_TOKENIZER_DEFLATE,
        "DeepSeek-V4.1-Flash tokenizer.json",
    )
}

pub fn minicpm_tokenizer() -> Result<Arc<Tokenizer>, TokenizerError> {
    load_tokenizer(
        &MINICPM_TOKENIZER,
        MINICPM_TOKENIZER_DEFLATE,
        "MiniCPM5-2B tokenizer.json",
    )
}

pub fn deepseek_chat_template() -> Result<&'static [u8], TokenizerError> {
    load_template(
        &DEEPSEEK_CHAT_TEMPLATE,
        DEEPSEEK_CHAT_TEMPLATE_DEFLATE,
        "DeepSeek-V4.1-Flash chat_template.jinja",
    )
}

pub fn minicpm_chat_template() -> Result<&'static [u8], TokenizerError> {
    load_template(
        &MINICPM_CHAT_TEMPLATE,
        MINICPM_CHAT_TEMPLATE_DEFLATE,
        "MiniCPM5-2B chat_template.jinja",
    )
}

fn load_tokenizer(
    cell: &'static OnceLock<Result<Arc<Tokenizer>, TokenizerError>>,
    compressed: &[u8],
    asset: &str,
) -> Result<Arc<Tokenizer>, TokenizerError> {
    cell.get_or_init(|| {
        Tokenizer::from_compressed_json(compressed)
            .map(Arc::new)
            .map_err(|error| error.with_context(asset))
    })
    .clone()
}

fn load_template(
    cell: &'static OnceLock<Result<Vec<u8>, TokenizerError>>,
    compressed: &[u8],
    asset: &str,
) -> Result<&'static [u8], TokenizerError> {
    match cell.get_or_init(|| {
        decompress_bytes(compressed).map_err(|error| error.with_context(asset))
    }) {
        Ok(bytes) => Ok(bytes.as_slice()),
        Err(error) => Err(error.clone()),
    }
}
