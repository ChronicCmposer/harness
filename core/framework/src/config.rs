use std::fmt;

use serde_json::Value;

use crate::error::{AgentError, strip_url_userinfo};
use crate::wire;

pub const DEFAULT_CONNECT_TIMEOUT_MS: u64 = 10_000;
pub const DEFAULT_READ_TIMEOUT_MS: u64 = 60_000;

#[derive(Clone, PartialEq)]
pub struct EndpointConfig {
    pub base_url: String,
    pub api_token: String,
    pub extra_headers: Vec<(String, String)>,
    pub connect_timeout_ms: u64,
    pub read_timeout_ms: u64,
}

impl EndpointConfig {
    pub fn new(base_url: impl Into<String>, api_token: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            api_token: api_token.into(),
            extra_headers: Vec::new(),
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            read_timeout_ms: DEFAULT_READ_TIMEOUT_MS,
        }
    }

    pub fn validate(&self) -> Result<(), AgentError> {
        validate_base_url(&self.base_url)?;
        if !self.api_token.is_empty()
            && self
                .api_token
                .chars()
                .any(|character| character.is_whitespace() || character.is_control())
        {
            return Err(AgentError::config(
                "endpoint api_token must not contain whitespace or control characters",
            ));
        }
        if self.connect_timeout_ms == 0 {
            return Err(AgentError::config(
                "endpoint connect_timeout_ms must be greater than zero",
            ));
        }
        if self.read_timeout_ms == 0 {
            return Err(AgentError::config(
                "endpoint read_timeout_ms must be greater than zero",
            ));
        }
        for (name, value) in &self.extra_headers {
            if name.is_empty()
                || name
                    .chars()
                    .any(|character| character.is_control() || character == ':' || character.is_whitespace())
            {
                return Err(AgentError::config("endpoint extra header name is invalid"));
            }
            if value
                .chars()
                .any(|character| character == '\r' || character == '\n' || character == '\0')
            {
                return Err(AgentError::config("endpoint extra header value is invalid"));
            }
        }
        Ok(())
    }
}

impl fmt::Debug for EndpointConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let safe_base_url = strip_url_userinfo(&self.base_url);
        let headers: Vec<(&str, &str)> = self
            .extra_headers
            .iter()
            .map(|(name, _)| (name.as_str(), "<redacted>"))
            .collect();
        f.debug_struct("EndpointConfig")
            .field("base_url", &safe_base_url)
            .field("api_token", &"<redacted>")
            .field("extra_headers", &headers)
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("read_timeout_ms", &self.read_timeout_ms)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateOptions {
    pub enable_thinking: Option<bool>,
    pub drop_thinking: Option<bool>,
    pub reasoning_effort: Option<String>,
    pub add_generation_prompt: bool,
}

impl Default for TemplateOptions {
    fn default() -> Self {
        Self {
            enable_thinking: None,
            drop_thinking: None,
            reasoning_effort: None,
            add_generation_prompt: true,
        }
    }
}

impl TemplateOptions {
    pub fn validate(&self) -> Result<(), AgentError> {
        if !self.add_generation_prompt {
            return Err(AgentError::config(
                "template add_generation_prompt must be enabled",
            ));
        }
        if let Some(reasoning_effort) = &self.reasoning_effort {
            if reasoning_effort.trim().is_empty() {
                return Err(AgentError::config(
                    "template reasoning_effort must not be empty",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ToolChoice {
    #[default]
    Auto,
    None,
    Required,
    Function(String),
}

impl ToolChoice {
    pub fn to_wire_json(&self) -> Value {
        wire::tool_choice_to_json(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelOptions {
    pub model: String,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub max_tokens: Option<u32>,
    pub reasoning_effort: Option<String>,
    pub tool_choice: ToolChoice,
    pub stream: bool,
}

impl ModelOptions {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            temperature: None,
            top_p: None,
            max_tokens: None,
            reasoning_effort: None,
            tool_choice: ToolChoice::Auto,
            stream: true,
        }
    }

    pub fn validate(&self) -> Result<(), AgentError> {
        if self.model.trim().is_empty() || self.model != self.model.trim() {
            return Err(AgentError::config(
                "model must be non-empty and have no surrounding whitespace",
            ));
        }
        if !self.stream {
            return Err(AgentError::config("model streaming must be enabled"));
        }
        if let Some(temperature) = self.temperature {
            if !temperature.is_finite() || temperature < 0.0 {
                return Err(AgentError::config(
                    "model temperature must be a finite non-negative number",
                ));
            }
        }
        if let Some(top_p) = self.top_p {
            if !top_p.is_finite() || !(0.0..=1.0).contains(&top_p) {
                return Err(AgentError::config(
                    "model top_p must be a finite number between 0 and 1",
                ));
            }
        }
        if let Some(max_tokens) = self.max_tokens {
            if max_tokens == 0 {
                return Err(AgentError::config(
                    "model max_tokens must be greater than zero",
                ));
            }
        }
        if let Some(reasoning_effort) = &self.reasoning_effort {
            if reasoning_effort.trim().is_empty() {
                return Err(AgentError::config(
                    "model reasoning_effort must not be empty",
                ));
            }
        }
        if let ToolChoice::Function(name) = &self.tool_choice {
            if name.trim().is_empty() {
                return Err(AgentError::config(
                    "model tool_choice function name must not be empty",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentConfig {
    pub endpoint: EndpointConfig,
    pub model: ModelOptions,
    pub template: TemplateOptions,
    pub system_prompt: String,
    pub initial_context: String,
}

impl AgentConfig {
    pub fn new(endpoint: EndpointConfig, model: ModelOptions) -> Self {
        Self {
            endpoint,
            model,
            template: TemplateOptions::default(),
            system_prompt: String::new(),
            initial_context: String::new(),
        }
    }

    pub fn with_system_prompt(mut self, system_prompt: impl Into<String>) -> Self {
        self.system_prompt = system_prompt.into();
        self
    }

    pub fn with_initial_context(mut self, initial_context: impl Into<String>) -> Self {
        self.initial_context = initial_context.into();
        self
    }

    pub fn validate(&self) -> Result<(), AgentError> {
        self.endpoint.validate()?;
        self.model.validate()?;
        self.template.validate()?;
        if let (Some(model_effort), Some(template_effort)) = (
            &self.model.reasoning_effort,
            &self.template.reasoning_effort,
        ) {
            if model_effort != template_effort {
                return Err(AgentError::config(
                    "model reasoning_effort and template reasoning_effort must match",
                ));
            }
        }
        Ok(())
    }
}

fn validate_base_url(base_url: &str) -> Result<(), AgentError> {
    if base_url.is_empty() {
        return Err(AgentError::config("endpoint base_url must not be empty"));
    }
    if base_url
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(AgentError::config(
            "endpoint base_url must not contain whitespace or control characters",
        ));
    }
    let Some(separator) = base_url.find("://") else {
        return Err(AgentError::config(
            "endpoint base_url must be an absolute URL",
        ));
    };
    let scheme = base_url[..separator].to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(AgentError::config(
            "endpoint base_url must use http or https",
        ));
    }
    let rest = &base_url[separator + 3..];
    let authority_end = rest
        .find(|character| character == '/' || character == '?' || character == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(AgentError::config(
            "endpoint base_url must include a host",
        ));
    }
    if authority.contains('@') {
        return Err(AgentError::config(
            "endpoint base_url must not contain userinfo",
        ));
    }
    Ok(())
}
