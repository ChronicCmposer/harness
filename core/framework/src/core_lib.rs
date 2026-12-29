pub mod cancel;
pub mod config;
pub mod config_file;
pub mod error;
pub mod types;
pub mod wire;

pub use cancel::CancellationToken;
pub use config::{
    AgentConfig, DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_READ_TIMEOUT_MS, EndpointConfig, ModelOptions,
    TemplateOptions, ToolChoice,
};
pub use config_file::{
    COMMON_CONFIG_FIELDS, CONFIG_FILE_NAME, ColorSettings, CommonConfig, ConfigError, ConfigFile,
    DEFAULT_AGENT_RESPONSE_COLOR, DEFAULT_CONTEXT_WINDOW_TOKENS, DEFAULT_MAX_TOOL_OUTPUT_BYTES,
    DEFAULT_MAX_TOOL_ROUNDS, DEFAULT_MODEL, DEFAULT_NOTIFICATION_COLOR,
    DEFAULT_RESERVED_OUTPUT_TOKENS, DEFAULT_SAFETY_MARGIN_TOKENS, DEFAULT_TEXT_COLOR,
    DEFAULT_THINKING_TEXT_COLOR, DEFAULT_TOOL_CALL_COLOR,
};
pub use error::{
    AgentError, HttpStatusClass, TransportKind, redact_excerpt, redact_secret, redact_secrets,
    strip_url_userinfo,
};
pub use types::{
    AssistantMessage, ChatMessage, ContextPruning, FunctionCall, MAX_SYNTHETIC_EVENT_FRAME_BYTES,
    MAX_SYNTHETIC_EVENT_ID_BYTES, MAX_SYNTHETIC_EVENT_KIND_BYTES,
    MAX_SYNTHETIC_EVENT_METADATA_BYTES, MAX_SYNTHETIC_EVENT_SOURCE_BYTES,
    MAX_SYNTHETIC_EVENT_TEXT_BYTES, SYNTHETIC_EVENT_ORIGIN, SyntheticEvent, ToolCall,
    ToolDefinition, ToolResult, TurnMetadata, TurnOutcome, UsageMetadata,
};
pub use wire::{
    CHAT_COMPLETIONS_PATH, ChatRequestInput, ChatRequestSpec, SESSION_HEADER, USER_AGENT,
    build_body, build_chat_request, build_headers, join_url, new_session_id,
};
