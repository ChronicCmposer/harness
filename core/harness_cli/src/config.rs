use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use framework_core::config_file::{self, CommonConfig};
use framework_core::ColorSettings;
use python_eval_config::PythonEvalConfig;
use serde::ser::{Serialize, SerializeStruct, Serializer};

pub use framework_core::config_file::{
    ConfigError, DEFAULT_AGENT_RESPONSE_COLOR, DEFAULT_CONTEXT_WINDOW_TOKENS,
    DEFAULT_MAX_TOOL_OUTPUT_BYTES, DEFAULT_MAX_TOOL_ROUNDS, DEFAULT_MODEL,
    DEFAULT_NOTIFICATION_COLOR, DEFAULT_RESERVED_OUTPUT_TOKENS, DEFAULT_SAFETY_MARGIN_TOKENS,
    DEFAULT_TEXT_COLOR, DEFAULT_THINKING_TEXT_COLOR, DEFAULT_TOOL_CALL_COLOR, read_line_from_stdin,
    stdin_is_tty,
};

pub const DEFAULT_PYTHON_TIMEOUT_SECONDS: u64 = 5;
pub const DEFAULT_PYTHON_OUTPUT_CAP_BYTES: usize = 16_384;
pub const DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES: usize = 256;

const HARNESS_EXTENSION_FIELDS: &[&str] = &[
    "pythonTimeoutSeconds",
    "pythonOutputCapBytes",
    "pythonStdoutTruncationBytes",
];

#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    pub api_token: String,
    pub base_url: String,
    pub model: String,
    pub system_prompt: String,
    pub context_window_tokens: usize,
    pub reserved_output_tokens: usize,
    pub safety_margin_tokens: usize,
    pub max_tool_output_bytes: usize,
    pub max_tool_rounds: usize,
    pub python_timeout_seconds: u64,
    pub python_output_cap_bytes: usize,
    pub python_stdout_truncation_bytes: usize,
    pub text_color: String,
    pub thinking_text_color: String,
    pub tool_call_color: String,
    pub agent_response_color: String,
    pub notification_color: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Config")
            .field("api_token", &"<redacted>")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("system_prompt", &self.system_prompt)
            .field("context_window_tokens", &self.context_window_tokens)
            .field("reserved_output_tokens", &self.reserved_output_tokens)
            .field("safety_margin_tokens", &self.safety_margin_tokens)
            .field("max_tool_output_bytes", &self.max_tool_output_bytes)
            .field("max_tool_rounds", &self.max_tool_rounds)
            .field("python_timeout_seconds", &self.python_timeout_seconds)
            .field("python_output_cap_bytes", &self.python_output_cap_bytes)
            .field(
                "python_stdout_truncation_bytes",
                &self.python_stdout_truncation_bytes,
            )
            .field("text_color", &self.text_color)
            .field("thinking_text_color", &self.thinking_text_color)
            .field("tool_call_color", &self.tool_call_color)
            .field("agent_response_color", &self.agent_response_color)
            .field("notification_color", &self.notification_color)
            .finish()
    }
}

impl Serialize for Config {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("Config", 17)?;
        state.serialize_field("apiToken", &self.api_token)?;
        state.serialize_field("baseUrl", &self.base_url)?;
        state.serialize_field("model", &self.model)?;
        state.serialize_field("systemPrompt", &self.system_prompt)?;
        state.serialize_field("contextWindowTokens", &self.context_window_tokens)?;
        state.serialize_field("reservedOutputTokens", &self.reserved_output_tokens)?;
        state.serialize_field("safetyMarginTokens", &self.safety_margin_tokens)?;
        state.serialize_field("maxToolOutputBytes", &self.max_tool_output_bytes)?;
        state.serialize_field("maxToolRounds", &self.max_tool_rounds)?;
        state.serialize_field("pythonTimeoutSeconds", &self.python_timeout_seconds)?;
        state.serialize_field("pythonOutputCapBytes", &self.python_output_cap_bytes)?;
        state.serialize_field(
            "pythonStdoutTruncationBytes",
            &self.python_stdout_truncation_bytes,
        )?;
        state.serialize_field("textColor", &self.text_color)?;
        state.serialize_field("thinkingTextColor", &self.thinking_text_color)?;
        state.serialize_field("toolCallColor", &self.tool_call_color)?;
        state.serialize_field("agentResponseColor", &self.agent_response_color)?;
        state.serialize_field("notificationColor", &self.notification_color)?;
        state.end()
    }
}

impl Config {
    pub fn with_required(api_token: String, base_url: String) -> Self {
        let common = CommonConfig::with_required(api_token, base_url);
        Self {
            api_token: common.api_token,
            base_url: common.base_url,
            model: common.model,
            system_prompt: common.system_prompt,
            context_window_tokens: common.context_window_tokens,
            reserved_output_tokens: common.reserved_output_tokens,
            safety_margin_tokens: common.safety_margin_tokens,
            max_tool_output_bytes: common.max_tool_output_bytes,
            max_tool_rounds: common.max_tool_rounds,
            python_timeout_seconds: DEFAULT_PYTHON_TIMEOUT_SECONDS,
            python_output_cap_bytes: DEFAULT_PYTHON_OUTPUT_CAP_BYTES,
            python_stdout_truncation_bytes: DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES,
            text_color: common.text_color,
            thinking_text_color: common.thinking_text_color,
            tool_call_color: common.tool_call_color,
            agent_response_color: common.agent_response_color,
            notification_color: common.notification_color,
        }
    }

    pub fn parse_json(input: &str) -> Result<Self, ConfigError> {
        parse_config_json(input)
    }

    pub fn validate(self) -> Result<Self, ConfigError> {
        validate_config(self)
    }

    pub fn python_eval_config(&self) -> PythonEvalConfig {
        PythonEvalConfig::new(
            Duration::from_secs(self.python_timeout_seconds),
            self.python_output_cap_bytes,
        )
        .with_stdout_truncation_bytes(self.python_stdout_truncation_bytes)
    }

    pub fn color_settings(&self) -> ColorSettings {
        ColorSettings {
            text: self.text_color.clone(),
            thinking: self.thinking_text_color.clone(),
            tool_call: self.tool_call_color.clone(),
            agent_response: self.agent_response_color.clone(),
            notification_color: self.notification_color.clone(),
        }
    }

    pub fn common_config(&self) -> CommonConfig {
        CommonConfig {
            api_token: self.api_token.clone(),
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            system_prompt: self.system_prompt.clone(),
            context_window_tokens: self.context_window_tokens,
            reserved_output_tokens: self.reserved_output_tokens,
            safety_margin_tokens: self.safety_margin_tokens,
            max_tool_output_bytes: self.max_tool_output_bytes,
            max_tool_rounds: self.max_tool_rounds,
            text_color: self.text_color.clone(),
            thinking_text_color: self.thinking_text_color.clone(),
            tool_call_color: self.tool_call_color.clone(),
            agent_response_color: self.agent_response_color.clone(),
            notification_color: self.notification_color.clone(),
        }
    }

    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        config_file::load_from_path::<Self>(path)
    }

    pub fn write_atomic(path: &Path, config: &Self) -> Result<(), ConfigError> {
        config_file::write_config_atomic(path, config)
    }
}

impl config_file::ConfigFile for Config {
    fn parse_json(input: &str) -> Result<Self, ConfigError> {
        parse_config_json(input)
    }

    fn from_credentials(api_token: String, base_url: String) -> Self {
        Self::with_required(api_token, base_url)
    }

    fn validate(self) -> Result<Self, ConfigError> {
        validate_config(self)
    }

    fn to_json(&self) -> Result<String, ConfigError> {
        serialize_config_json(self)
    }
}

fn parse_config_json(input: &str) -> Result<Config, ConfigError> {
    let object = config_file::parse_config_object(input, HARNESS_EXTENSION_FIELDS)?;
    let common = CommonConfig::from_object(&object)?;
    let config = Config {
        api_token: common.api_token,
        base_url: common.base_url,
        model: common.model,
        system_prompt: common.system_prompt,
        context_window_tokens: common.context_window_tokens,
        reserved_output_tokens: common.reserved_output_tokens,
        safety_margin_tokens: common.safety_margin_tokens,
        max_tool_output_bytes: common.max_tool_output_bytes,
        max_tool_rounds: common.max_tool_rounds,
        python_timeout_seconds: config_file::optional_u64(
            &object,
            "pythonTimeoutSeconds",
            DEFAULT_PYTHON_TIMEOUT_SECONDS,
        )?,
        python_output_cap_bytes: config_file::optional_usize(
            &object,
            "pythonOutputCapBytes",
            DEFAULT_PYTHON_OUTPUT_CAP_BYTES,
        )?,
        python_stdout_truncation_bytes: config_file::optional_usize(
            &object,
            "pythonStdoutTruncationBytes",
            DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES,
        )?,
        text_color: common.text_color,
        thinking_text_color: common.thinking_text_color,
        tool_call_color: common.tool_call_color,
        agent_response_color: common.agent_response_color,
        notification_color: common.notification_color,
    };
    validate_config(config)
}

fn validate_config(config: Config) -> Result<Config, ConfigError> {
    config_file::validate_endpoint(&config.base_url, &config.api_token)?;
    config_file::validate_model(&config.model)?;
    config_file::validate_color(&config.text_color, "textColor")?;
    config_file::validate_color(&config.thinking_text_color, "thinkingTextColor")?;
    config_file::validate_color(&config.tool_call_color, "toolCallColor")?;
    config_file::validate_color(&config.agent_response_color, "agentResponseColor")?;
    config_file::validate_color(&config.notification_color, "notificationColor")?;
    config_file::validate_limits(config.safety_margin_tokens, config.max_tool_rounds)?;
    let python = config.python_eval_config();
    if python.timeout.is_zero() {
        return Err(ConfigError::new(
            "invalid config: pythonTimeoutSeconds must be greater than zero",
        ));
    }
    if python.output_cap_bytes == 0 {
        return Err(ConfigError::new(
            "invalid config: pythonOutputCapBytes must be greater than zero",
        ));
    }
    if python.stdout_truncation_bytes == 0 {
        return Err(ConfigError::new(
            "invalid config: pythonStdoutTruncationBytes must be greater than zero",
        ));
    }
    config_file::validate_context_budget(
        config.context_window_tokens,
        config.reserved_output_tokens,
        config.safety_margin_tokens,
        config.max_tool_output_bytes,
    )?;
    Ok(config)
}

fn serialize_config_json(config: &Config) -> Result<String, ConfigError> {
    let mut json = serde_json::to_string_pretty(config)
        .map_err(|error| ConfigError::new(format!("encode config: {error}")))?;
    json.push('\n');
    Ok(json)
}

pub fn config_path_from(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, ConfigError> {
    config_file::config_path_from("harness", xdg_config_home, home)
}

pub fn config_path() -> Result<PathBuf, ConfigError> {
    config_file::config_path("harness")
}

pub fn resolve_config_path(path: &Path) -> Result<PathBuf, ConfigError> {
    config_file::resolve_config_path(path)
}

pub fn load_or_bootstrap_with<W, F>(
    path: &Path,
    prompt: &mut W,
    read_line: F,
) -> Result<Config, ConfigError>
where
    W: io::Write,
    F: FnMut(bool) -> Result<String, ConfigError>,
{
    config_file::load_or_bootstrap_with::<Config, W, F>(path, prompt, read_line)
}

pub fn load_or_bootstrap_from_env() -> Result<Config, ConfigError> {
    let path = config_path()?;
    let stderr = io::stderr();
    let mut prompt = stderr.lock();
    let mut reader = read_line_from_stdin;
    load_or_bootstrap_with(&path, &mut prompt, &mut reader)
}
