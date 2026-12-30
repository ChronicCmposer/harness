pub mod agent;
pub mod budget;
pub mod build_info;
pub mod context;
pub mod history;
pub mod observer;
mod parallel;
pub mod policy;
pub mod prompt;
pub mod sse;
pub mod tokenizer;
pub mod tools;
pub mod transport;

pub use framework_core::{cancel, config, config_file, error, types, wire};

pub use agent::{
    Agent, AgentBuilder, DEFAULT_MAX_TOOL_ROUNDS, StepNotification, StepNotificationSource,
    TurnReport, default_max_parallel_tools, validate_initial_context,
};
pub use budget::{
    ContextBudget, DEFAULT_MAX_TOOL_OUTPUT_BYTES, DEFAULT_SAFETY_MARGIN_TOKENS,
};
pub use build_info::{
    BUILD_INFO_TOOL_DESCRIPTION, BUILD_INFO_TOOL_NAME, BuildInfo, BuildInfoError, BuildInfoTool,
    libharness_build_info,
};
pub use context::{ContextError, ContextManager, RequestProjection};
pub use framework_core::{
    AgentConfig, AgentError, AssistantMessage, CHAT_COMPLETIONS_PATH, CancellationToken,
    ChatMessage, ChatRequestInput, ChatRequestSpec, ContextPruning, DEFAULT_CONNECT_TIMEOUT_MS,
    DEFAULT_READ_TIMEOUT_MS, EndpointConfig, FunctionCall, HttpStatusClass,
    MAX_SYNTHETIC_EVENT_FRAME_BYTES, MAX_SYNTHETIC_EVENT_ID_BYTES,
    MAX_SYNTHETIC_EVENT_KIND_BYTES, MAX_SYNTHETIC_EVENT_METADATA_BYTES,
    MAX_SYNTHETIC_EVENT_SOURCE_BYTES, MAX_SYNTHETIC_EVENT_TEXT_BYTES, ModelOptions,
    SESSION_HEADER, SYNTHETIC_EVENT_ORIGIN, SyntheticEvent, TemplateOptions, ToolCall,
    ToolChoice, ToolDefinition, ToolResult, TransportKind, TurnMetadata, TurnOutcome, USER_AGENT,
    UsageMetadata, build_body, build_chat_request, build_headers, join_url, new_session_id,
    redact_excerpt, redact_secret, redact_secrets, strip_url_userinfo,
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
