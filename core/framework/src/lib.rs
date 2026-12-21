pub mod agent;
pub mod budget;
pub mod cancel;
pub mod config;
pub mod context;
pub mod error;
pub mod history;
pub mod observer;
mod parallel;
pub mod policy;
pub mod prompt;
pub mod sse;
pub mod tokenizer;
pub mod tools;
pub mod transport;
pub mod types;
pub mod wire;

pub use agent::{
    Agent, AgentBuilder, DEFAULT_MAX_TOOL_ROUNDS, TurnReport, default_max_parallel_tools,
};
pub use budget::{
    ContextBudget, DEFAULT_MAX_TOOL_OUTPUT_BYTES, DEFAULT_SAFETY_MARGIN_TOKENS,
};
pub use cancel::CancellationToken;
pub use config::{
    AgentConfig, DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_READ_TIMEOUT_MS, EndpointConfig, ModelOptions,
    TemplateOptions, ToolChoice,
};
pub use context::{ContextError, ContextManager, RequestProjection};
pub use error::{
    AgentError, HttpStatusClass, TransportKind, redact_excerpt, redact_secret, redact_secrets,
    strip_url_userinfo,
};
pub use history::{
    ConversationHistory, TOOL_OUTPUT_ELISION_MARKER, ToolResultEntry, Turn, TurnStep,
    cap_tool_output,
};
pub use observer::Observer;
pub use policy::{PendingToolCall, ToolDecision, ToolPolicy};
pub use sse::{SseEvent, SseParser, StreamAssembler};
pub use prompt::{
    DEEPSEEK_CHAT_TEMPLATE_SHA256, DeepSeekRenderer, DeepSeekTemplateOptions, DeepSeekThinkingMode,
    ExactPromptCounter, MINICPM_CHAT_TEMPLATE_SHA256, MiniCpmRenderer, MiniCpmTemplateOptions,
    PromptError, PromptInput, PromptRenderer, PromptTokenCounter, deepseek_exact_prompt_counter,
    deepseek_prompt_renderer, exact_prompt_counter_for_family, exact_prompt_counter_for_model,
    minicpm_exact_prompt_counter, minicpm_prompt_renderer, prompt_renderer_for_family,
    prompt_renderer_for_model, verify_deepseek_template, verify_minicpm_template,
};
pub use tokenizer::{
    ConservativeCounter, DEEPSEEK_V41_FLASH_ALIASES, MINICPM5_2B_ALIASES, ModelFamily, TokenCounter,
    TokenCounterConfig, Tokenizer, TokenizerCounter, TokenizerError, deepseek_chat_template,
    deepseek_tokenizer, infer_model_family, minicpm_chat_template, minicpm_tokenizer,
    normalize_model_name, token_counter_for_family, token_counter_for_model,
};
pub use tools::{
    Tool, ToolRegistry, empty_parameters, malformed_arguments, parse_arguments, require_object,
    tool_definition,
};
pub use transport::{
    DEFAULT_BODY_EXCERPT_BYTES, HttpClient, HttpRequest, HttpResponse,
};
pub use types::{
    AssistantMessage, ChatMessage, ContextPruning, FunctionCall, ToolCall, ToolDefinition,
    ToolResult, TurnMetadata, TurnOutcome, UsageMetadata,
};
pub use wire::{
    CHAT_COMPLETIONS_PATH, ChatRequestInput, ChatRequestSpec, SESSION_HEADER, USER_AGENT,
    build_body, build_chat_request, build_headers, join_url,
};
