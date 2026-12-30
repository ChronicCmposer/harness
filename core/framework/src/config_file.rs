use std::env;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::config::{EndpointConfig, ModelOptions};
use crate::error::AgentError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColorSettings {
    pub text: String,
    pub thinking: String,
    pub tool_call: String,
    pub agent_response: String,
    pub notification_color: String,
}

impl ColorSettings {
    pub fn from_common_config(config: &CommonConfig) -> Self {
        Self {
            text: config.text_color.clone(),
            thinking: config.thinking_text_color.clone(),
            tool_call: config.tool_call_color.clone(),
            agent_response: config.agent_response_color.clone(),
            notification_color: config.notification_color.clone(),
        }
    }
}

pub const CONFIG_FILE_NAME: &str = "config.json";
pub const DEFAULT_MODEL: &str = "minicpm5-2b";
pub const DEFAULT_CONTEXT_WINDOW_TOKENS: usize = 131_072;
pub const DEFAULT_RESERVED_OUTPUT_TOKENS: usize = 8_192;
pub const DEFAULT_SAFETY_MARGIN_TOKENS: usize = 64;
pub const DEFAULT_MAX_TOOL_OUTPUT_BYTES: usize = 16_384;
pub const DEFAULT_MAX_TOOL_ROUNDS: usize = 16;
pub const DEFAULT_TEXT_COLOR: &str = "#ffffff";
pub const DEFAULT_THINKING_TEXT_COLOR: &str = "#b0b0b0";
pub const DEFAULT_TOOL_CALL_COLOR: &str = "#ffffff";
pub const DEFAULT_AGENT_RESPONSE_COLOR: &str = "#ffffff";
pub const DEFAULT_NOTIFICATION_COLOR: &str = "#ffffff";

pub const COMMON_CONFIG_FIELDS: &[&str] = &[
    "apiToken",
    "baseUrl",
    "model",
    "systemPrompt",
    "contextWindowTokens",
    "reservedOutputTokens",
    "safetyMarginTokens",
    "maxToolOutputBytes",
    "maxToolRounds",
    "textColor",
    "thinkingTextColor",
    "toolCallColor",
    "agentResponseColor",
    "notificationColor",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    message: String,
}

impl ConfigError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ConfigError {}

impl From<io::Error> for ConfigError {
    fn from(error: io::Error) -> Self {
        Self::new(error.to_string())
    }
}

pub trait ConfigFile: Sized {
    fn parse_json(input: &str) -> Result<Self, ConfigError>;
    fn from_credentials(api_token: String, base_url: String) -> Self;
    fn validate(self) -> Result<Self, ConfigError>;
    fn to_json(&self) -> Result<String, ConfigError>;
}

#[derive(Clone, PartialEq, Eq)]
pub struct CommonConfig {
    pub api_token: String,
    pub base_url: String,
    pub model: String,
    pub system_prompt: String,
    pub context_window_tokens: usize,
    pub reserved_output_tokens: usize,
    pub safety_margin_tokens: usize,
    pub max_tool_output_bytes: usize,
    pub max_tool_rounds: usize,
    pub text_color: String,
    pub thinking_text_color: String,
    pub tool_call_color: String,
    pub agent_response_color: String,
    pub notification_color: String,
}

impl fmt::Debug for CommonConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommonConfig")
            .field("api_token", &"<redacted>")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("system_prompt", &self.system_prompt)
            .field("context_window_tokens", &self.context_window_tokens)
            .field("reserved_output_tokens", &self.reserved_output_tokens)
            .field("safety_margin_tokens", &self.safety_margin_tokens)
            .field("max_tool_output_bytes", &self.max_tool_output_bytes)
            .field("max_tool_rounds", &self.max_tool_rounds)
            .field("text_color", &self.text_color)
            .field("thinking_text_color", &self.thinking_text_color)
            .field("tool_call_color", &self.tool_call_color)
            .field("agent_response_color", &self.agent_response_color)
            .field("notification_color", &self.notification_color)
            .finish()
    }
}

impl CommonConfig {
    pub fn with_required(api_token: String, base_url: String) -> Self {
        Self {
            api_token,
            base_url,
            model: DEFAULT_MODEL.to_owned(),
            system_prompt: String::new(),
            context_window_tokens: DEFAULT_CONTEXT_WINDOW_TOKENS,
            reserved_output_tokens: DEFAULT_RESERVED_OUTPUT_TOKENS,
            safety_margin_tokens: DEFAULT_SAFETY_MARGIN_TOKENS,
            max_tool_output_bytes: DEFAULT_MAX_TOOL_OUTPUT_BYTES,
            max_tool_rounds: DEFAULT_MAX_TOOL_ROUNDS,
            text_color: DEFAULT_TEXT_COLOR.to_owned(),
            thinking_text_color: DEFAULT_THINKING_TEXT_COLOR.to_owned(),
            tool_call_color: DEFAULT_TOOL_CALL_COLOR.to_owned(),
            agent_response_color: DEFAULT_AGENT_RESPONSE_COLOR.to_owned(),
            notification_color: DEFAULT_NOTIFICATION_COLOR.to_owned(),
        }
    }

    pub fn parse_json(input: &str) -> Result<Self, ConfigError> {
        parse_common_config_json(input)
    }

    pub fn parse_json_with_extensions(
        input: &str,
        extension_fields: &[&str],
    ) -> Result<Self, ConfigError> {
        let object = parse_config_object(input, extension_fields)?;
        validate_common_config(Self::from_object(&object)?)
    }

    pub fn from_object(object: &Map<String, Value>) -> Result<Self, ConfigError> {
        Ok(Self {
            api_token: optional_string(object, "apiToken", "")?,
            base_url: required_string(object, "baseUrl")?,
            model: optional_string(object, "model", DEFAULT_MODEL)?,
            system_prompt: optional_string(object, "systemPrompt", "")?,
            context_window_tokens: optional_usize(
                object,
                "contextWindowTokens",
                DEFAULT_CONTEXT_WINDOW_TOKENS,
            )?,
            reserved_output_tokens: optional_usize(
                object,
                "reservedOutputTokens",
                DEFAULT_RESERVED_OUTPUT_TOKENS,
            )?,
            safety_margin_tokens: optional_usize(
                object,
                "safetyMarginTokens",
                DEFAULT_SAFETY_MARGIN_TOKENS,
            )?,
            max_tool_output_bytes: optional_usize(
                object,
                "maxToolOutputBytes",
                DEFAULT_MAX_TOOL_OUTPUT_BYTES,
            )?,
            max_tool_rounds: optional_usize(object, "maxToolRounds", DEFAULT_MAX_TOOL_ROUNDS)?,
            text_color: optional_string(object, "textColor", DEFAULT_TEXT_COLOR)?,
            thinking_text_color: optional_string(
                object,
                "thinkingTextColor",
                DEFAULT_THINKING_TEXT_COLOR,
            )?,
            tool_call_color: optional_string(object, "toolCallColor", DEFAULT_TOOL_CALL_COLOR)?,
            agent_response_color: optional_string(
                object,
                "agentResponseColor",
                DEFAULT_AGENT_RESPONSE_COLOR,
            )?,
            notification_color: optional_string(
                object,
                "notificationColor",
                DEFAULT_NOTIFICATION_COLOR,
            )?,
        })
    }

    pub fn validate(self) -> Result<Self, ConfigError> {
        validate_common_config(self)
    }

    pub fn to_json(&self) -> Result<String, ConfigError> {
        serialize_common_config(self)
    }
}

impl ConfigFile for CommonConfig {
    fn parse_json(input: &str) -> Result<Self, ConfigError> {
        parse_common_config_json(input)
    }

    fn from_credentials(api_token: String, base_url: String) -> Self {
        Self::with_required(api_token, base_url)
    }

    fn validate(self) -> Result<Self, ConfigError> {
        validate_common_config(self)
    }

    fn to_json(&self) -> Result<String, ConfigError> {
        serialize_common_config(self)
    }
}

fn parse_common_config_json(input: &str) -> Result<CommonConfig, ConfigError> {
    let object = parse_config_object(input, &[])?;
    validate_common_config(CommonConfig::from_object(&object)?)
}

fn validate_common_config(config: CommonConfig) -> Result<CommonConfig, ConfigError> {
    validate_endpoint(&config.base_url, &config.api_token)?;
    validate_model(&config.model)?;
    validate_color(&config.text_color, "textColor")?;
    validate_color(&config.thinking_text_color, "thinkingTextColor")?;
    validate_color(&config.tool_call_color, "toolCallColor")?;
    validate_color(&config.agent_response_color, "agentResponseColor")?;
    validate_color(&config.notification_color, "notificationColor")?;
    validate_limits(config.safety_margin_tokens, config.max_tool_rounds)?;
    validate_context_budget(
        config.context_window_tokens,
        config.reserved_output_tokens,
        config.safety_margin_tokens,
        config.max_tool_output_bytes,
    )?;
    Ok(config)
}

fn serialize_common_config(config: &CommonConfig) -> Result<String, ConfigError> {
    let mut object = Map::new();
    object.insert(
        "apiToken".to_owned(),
        Value::String(config.api_token.clone()),
    );
    object.insert("baseUrl".to_owned(), Value::String(config.base_url.clone()));
    object.insert("model".to_owned(), Value::String(config.model.clone()));
    object.insert(
        "systemPrompt".to_owned(),
        Value::String(config.system_prompt.clone()),
    );
    object.insert(
        "contextWindowTokens".to_owned(),
        Value::from(config.context_window_tokens),
    );
    object.insert(
        "reservedOutputTokens".to_owned(),
        Value::from(config.reserved_output_tokens),
    );
    object.insert(
        "safetyMarginTokens".to_owned(),
        Value::from(config.safety_margin_tokens),
    );
    object.insert(
        "maxToolOutputBytes".to_owned(),
        Value::from(config.max_tool_output_bytes),
    );
    object.insert(
        "maxToolRounds".to_owned(),
        Value::from(config.max_tool_rounds),
    );
    object.insert(
        "textColor".to_owned(),
        Value::String(config.text_color.clone()),
    );
    object.insert(
        "thinkingTextColor".to_owned(),
        Value::String(config.thinking_text_color.clone()),
    );
    object.insert(
        "toolCallColor".to_owned(),
        Value::String(config.tool_call_color.clone()),
    );
    object.insert(
        "agentResponseColor".to_owned(),
        Value::String(config.agent_response_color.clone()),
    );
    object.insert(
        "notificationColor".to_owned(),
        Value::String(config.notification_color.clone()),
    );
    let mut json = serde_json::to_string_pretty(&Value::Object(object))
        .map_err(|error| ConfigError::new(format!("encode config: {error}")))?;
    json.push('\n');
    Ok(json)
}

pub fn parse_config_object(
    input: &str,
    extension_fields: &[&str],
) -> Result<Map<String, Value>, ConfigError> {
    let value: Value = serde_json::from_str(input)
        .map_err(|error| ConfigError::new(format!("invalid config: {error}")))?;
    let Value::Object(object) = value else {
        return Err(ConfigError::new(
            "invalid config: top-level value must be an object",
        ));
    };
    if let Some(key) = object.keys().find(|key| {
        !COMMON_CONFIG_FIELDS.contains(&key.as_str())
            && !extension_fields.contains(&key.as_str())
    }) {
        return Err(ConfigError::new(format!(
            "invalid config: unknown field '{key}'"
        )));
    }
    Ok(object)
}

pub fn required_string(object: &Map<String, Value>, key: &str) -> Result<String, ConfigError> {
    match object.get(key) {
        None => Err(ConfigError::new(format!(
            "invalid config: missing required field '{key}'"
        ))),
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(ConfigError::new(format!(
            "invalid config: {key} must be a string"
        ))),
    }
}

pub fn optional_string(
    object: &Map<String, Value>,
    key: &str,
    default: &str,
) -> Result<String, ConfigError> {
    match object.get(key) {
        None => Ok(default.to_owned()),
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(ConfigError::new(format!(
            "invalid config: {key} must be a string"
        ))),
    }
}

pub fn optional_u64(
    object: &Map<String, Value>,
    key: &str,
    default: u64,
) -> Result<u64, ConfigError> {
    match object.get(key) {
        None => Ok(default),
        Some(Value::Number(number)) => number.as_u64().ok_or_else(|| {
            ConfigError::new(format!(
                "invalid config: {key} must be a non-negative integer"
            ))
        }),
        Some(_) => Err(ConfigError::new(format!(
            "invalid config: {key} must be a non-negative integer"
        ))),
    }
}

pub fn optional_usize(
    object: &Map<String, Value>,
    key: &str,
    default: usize,
) -> Result<usize, ConfigError> {
    let value = optional_u64(object, key, default as u64)?;
    usize::try_from(value)
        .map_err(|_| ConfigError::new(format!("invalid config: {key} is out of range")))
}

pub fn validate_endpoint(base_url: &str, api_token: &str) -> Result<(), ConfigError> {
    EndpointConfig::new(base_url.to_owned(), api_token.to_owned())
        .validate()
        .map_err(invalid_framework_error)?;
    validate_base_url_authority(base_url)
}

pub fn validate_model(model: &str) -> Result<(), ConfigError> {
    if model.trim().is_empty() {
        return Err(ConfigError::new("invalid config: model must not be empty"));
    }
    if model != model.trim()
        || model
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(ConfigError::new(
            "invalid config: model must be a bare wire model id without whitespace or control characters",
        ));
    }
    if model.contains('/') {
        return Err(ConfigError::new(
            "invalid config: model must be a bare wire model id without a provider prefix",
        ));
    }
    ModelOptions::new(model.to_owned())
        .validate()
        .map_err(invalid_framework_error)
}

pub fn validate_color(value: &str, field: &str) -> Result<(), ConfigError> {
    let bytes = value.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return Err(ConfigError::new(format!(
            "invalid config: {field} must be #RRGGBB"
        )));
    }
    Ok(())
}

pub fn validate_limits(
    safety_margin_tokens: usize,
    max_tool_rounds: usize,
) -> Result<(), ConfigError> {
    if safety_margin_tokens == 0 {
        return Err(ConfigError::new(
            "invalid config: safetyMarginTokens must be greater than zero",
        ));
    }
    if max_tool_rounds == 0 {
        return Err(ConfigError::new(
            "invalid config: maxToolRounds must be greater than zero",
        ));
    }
    Ok(())
}

pub fn validate_context_budget(
    context_window_tokens: usize,
    reserved_output_tokens: usize,
    safety_margin_tokens: usize,
    max_tool_output_bytes: usize,
) -> Result<(), ConfigError> {
    if context_window_tokens == 0 {
        return Err(invalid_budget(
            "context_window_tokens",
            "must be greater than zero",
        ));
    }
    if reserved_output_tokens == 0 {
        return Err(invalid_budget(
            "reserved_output_tokens",
            "must be greater than zero",
        ));
    }
    if max_tool_output_bytes == 0 {
        return Err(invalid_budget(
            "max_tool_output_bytes",
            "must be greater than zero",
        ));
    }
    let reserved_and_margin = reserved_output_tokens
        .checked_add(safety_margin_tokens)
        .ok_or_else(|| {
            invalid_budget(
                "safety_margin_tokens",
                "reserved_output_tokens plus safety_margin_tokens overflows",
            )
        })?;
    if reserved_and_margin >= context_window_tokens {
        return Err(invalid_budget(
            "context_window_tokens",
            "must exceed reserved_output_tokens plus safety_margin_tokens",
        ));
    }
    Ok(())
}

fn invalid_budget(field: &str, message: &str) -> ConfigError {
    ConfigError::new(format!(
        "invalid config: invalid context budget field {field}: {message}"
    ))
}

fn invalid_framework_error(error: AgentError) -> ConfigError {
    let message = match error {
        AgentError::Config { message } => message,
        other => other.to_string(),
    };
    ConfigError::new(format!("invalid config: {message}"))
}

fn validate_base_url_authority(base_url: &str) -> Result<(), ConfigError> {
    let Some(separator) = base_url.find("://") else {
        return Ok(());
    };
    let rest = &base_url[separator + 3..];
    let authority_end = rest
        .find(|character| character == '/' || character == '?' || character == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if let Some(after_bracket) = authority.strip_prefix('[') {
        let close = after_bracket
            .find(']')
            .ok_or_else(|| ConfigError::new("invalid config: baseUrl has an invalid host"))?;
        if close == 0 {
            return Err(ConfigError::new(
                "invalid config: baseUrl must include a host",
            ));
        }
        let suffix = &after_bracket[close + 1..];
        if !suffix.is_empty() {
            let port = suffix.strip_prefix(':').ok_or_else(|| {
                ConfigError::new("invalid config: baseUrl has an invalid authority")
            })?;
            validate_port(port)?;
        }
        return Ok(());
    }
    let mut parts = authority.split(':');
    let host = parts.next().unwrap_or("");
    if host.is_empty() {
        return Err(ConfigError::new(
            "invalid config: baseUrl must include a host",
        ));
    }
    if let Some(port) = parts.next() {
        validate_port(port)?;
    }
    if parts.next().is_some() {
        return Err(ConfigError::new(
            "invalid config: baseUrl has an invalid host or port",
        ));
    }
    Ok(())
}

fn validate_port(port: &str) -> Result<(), ConfigError> {
    if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(ConfigError::new(
            "invalid config: baseUrl has an invalid port",
        ));
    }
    let parsed: u32 = port
        .parse()
        .map_err(|_| ConfigError::new("invalid config: baseUrl has an invalid port"))?;
    if parsed == 0 || parsed > 65_535 {
        return Err(ConfigError::new(
            "invalid config: baseUrl has an invalid port",
        ));
    }
    Ok(())
}

pub fn config_path_from(
    app_dir: &str,
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, ConfigError> {
    if app_dir.is_empty() {
        return Err(ConfigError::new(
            "cannot resolve config directory: application directory name must not be empty",
        ));
    }
    let base = match xdg_config_home {
        Some(path) if !path.as_os_str().is_empty() => path.to_path_buf(),
        _ => match home {
            Some(path) if !path.as_os_str().is_empty() => path.join(".config"),
            _ => {
                return Err(ConfigError::new(
                    "cannot resolve config directory: set XDG_CONFIG_HOME or HOME",
                ))
            }
        },
    };
    Ok(base.join(app_dir).join(CONFIG_FILE_NAME))
}

pub fn config_path(app_dir: &str) -> Result<PathBuf, ConfigError> {
    let xdg = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = env::var_os("HOME").map(PathBuf::from);
    config_path_with_override_from(app_dir, None, xdg.as_deref(), home.as_deref())
}

pub fn config_path_with_override_from(
    app_dir: &str,
    override_path: Option<&Path>,
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, ConfigError> {
    match override_path {
        Some(path) if !path.as_os_str().is_empty() => Ok(path.to_path_buf()),
        Some(_) => Err(ConfigError::new(
            "config path override must not be empty",
        )),
        None => config_path_from(app_dir, xdg_config_home, home),
    }
}

pub fn config_path_with_override(
    app_dir: &str,
    override_path: Option<&Path>,
) -> Result<PathBuf, ConfigError> {
    let xdg = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = env::var_os("HOME").map(PathBuf::from);
    config_path_with_override_from(app_dir, override_path, xdg.as_deref(), home.as_deref())
}

pub fn resolve_config_path(path: &Path) -> Result<PathBuf, ConfigError> {
    fs::canonicalize(path).map_err(|error| {
        ConfigError::new(format!("resolve config path {}: {error}", path.display()))
    })
}

pub fn load_from_path<C: ConfigFile>(path: &Path) -> Result<C, ConfigError> {
    let contents = fs::read_to_string(path)
        .map_err(|error| ConfigError::new(format!("read config {}: {error}", path.display())))?;
    C::parse_json(&contents)
}

pub fn write_config_atomic<C: ConfigFile>(path: &Path, config: &C) -> Result<(), ConfigError> {
    let json = config.to_json()?;
    write_atomic(path, json.as_bytes())
}

pub fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), ConfigError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|error| {
                ConfigError::new(format!(
                    "create config directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ConfigError::new(format!("invalid config path {}", path.display())))?;
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let temp_path = directory.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        nanos
    ));
    if let Err(error) = write_temp_file(&temp_path, contents) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(ConfigError::new(format!(
            "replace config {}: {error}",
            path.display()
        )));
    }
    Ok(())
}

fn write_temp_file(path: &Path, contents: &[u8]) -> Result<(), ConfigError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| {
        ConfigError::new(format!("create temp config {}: {error}", path.display()))
    })?;
    file.write_all(contents).map_err(|error| {
        ConfigError::new(format!("write temp config {}: {error}", path.display()))
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|error| {
                ConfigError::new(format!(
                    "set temp config permissions {}: {error}",
                    path.display()
                ))
            })?;
    }
    file.sync_all()
        .map_err(|error| ConfigError::new(format!("sync temp config {}: {error}", path.display())))?;
    Ok(())
}

pub fn load_or_bootstrap_with<C, W, F>(
    path: &Path,
    prompt: &mut W,
    read_line: F,
) -> Result<C, ConfigError>
where
    C: ConfigFile,
    W: Write,
    F: FnMut(bool) -> Result<String, ConfigError>,
{
    load_or_bootstrap_checked(path, prompt, read_line, true)
}

pub fn load_or_bootstrap_tty_with<C, W, F>(
    path: &Path,
    prompt: &mut W,
    read_line: F,
    is_tty: bool,
) -> Result<C, ConfigError>
where
    C: ConfigFile,
    W: Write,
    F: FnMut(bool) -> Result<String, ConfigError>,
{
    load_or_bootstrap_checked(path, prompt, read_line, is_tty)
}

fn load_or_bootstrap_checked<C, W, F>(
    path: &Path,
    prompt: &mut W,
    mut read_line: F,
    is_tty: bool,
) -> Result<C, ConfigError>
where
    C: ConfigFile,
    W: Write,
    F: FnMut(bool) -> Result<String, ConfigError>,
{
    match fs::read_to_string(path) {
        Ok(contents) => return C::parse_json(&contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(ConfigError::new(format!(
                "read config {}: {error}",
                path.display()
            )))
        }
    }
    if !is_tty {
        return Err(ConfigError::new(format!(
            "config file {} does not exist and stdin is not a terminal",
            path.display()
        )));
    }
    write_prompt(prompt, b"apiToken (optional): ")?;
    let api_token = read_line(true)?;
    write_prompt(prompt, b"baseUrl: ")?;
    let base_url = read_line(false)?;
    let config = C::from_credentials(api_token, base_url).validate()?;
    write_config_atomic(path, &config)?;
    Ok(config)
}

fn write_prompt<W: Write>(prompt: &mut W, text: &[u8]) -> Result<(), ConfigError> {
    prompt
        .write_all(text)
        .map_err(|error| ConfigError::new(format!("write prompt: {error}")))?;
    prompt
        .flush()
        .map_err(|error| ConfigError::new(format!("flush prompt: {error}")))?;
    Ok(())
}

pub fn load_or_bootstrap_from_env<C: ConfigFile>(
    app_dir: &str,
    override_path: Option<&Path>,
) -> Result<C, ConfigError> {
    let path = config_path_with_override(app_dir, override_path)?;
    let stderr = io::stderr();
    let mut prompt = stderr.lock();
    let mut read_line = read_line_from_stdin;
    load_or_bootstrap_tty_with(&path, &mut prompt, &mut read_line, stdin_is_tty())
}

pub fn load_or_bootstrap_common_from_env(
    app_dir: &str,
    override_path: Option<&Path>,
) -> Result<CommonConfig, ConfigError> {
    load_or_bootstrap_from_env(app_dir, override_path)
}

pub fn stdin_is_tty() -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::isatty(libc::STDIN_FILENO) == 1 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub fn read_line_from_stdin(secret: bool) -> Result<String, ConfigError> {
    if secret && stdin_is_tty() {
        read_secret_line_tty()
    } else {
        read_plain_stdin_line()
    }
}

#[cfg(unix)]
fn read_plain_stdin_line() -> Result<String, ConfigError> {
    let mut bytes = Vec::new();
    loop {
        let mut byte = 0u8;
        let read = unsafe { libc::read(libc::STDIN_FILENO, (&mut byte as *mut u8).cast(), 1) };
        if read < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(ConfigError::new(format!("read stdin: {error}")));
        }
        if read == 0 {
            if bytes.is_empty() {
                return Err(ConfigError::new("unexpected end of input"));
            }
            break;
        }
        bytes.push(byte);
        if byte == b'\n' {
            break;
        }
    }
    let line = String::from_utf8(bytes)
        .map_err(|_| ConfigError::new("read stdin: stream did not contain valid UTF-8"))?;
    Ok(strip_line_ending(line))
}

#[cfg(not(unix))]
fn read_plain_stdin_line() -> Result<String, ConfigError> {
    use std::io::BufRead;

    let stdin = io::stdin();
    let mut input = stdin.lock();
    let mut line = String::new();
    let read = input
        .read_line(&mut line)
        .map_err(|error| ConfigError::new(format!("read stdin: {error}")))?;
    if read == 0 {
        return Err(ConfigError::new("unexpected end of input"));
    }
    Ok(strip_line_ending(line))
}

#[cfg(unix)]
fn read_secret_line_tty() -> Result<String, ConfigError> {
    use std::os::unix::io::AsRawFd;
    let stdin = io::stdin();
    let fd = stdin.as_raw_fd();
    let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
    if unsafe { libc::tcgetattr(fd, &mut original) } != 0 {
        return read_plain_stdin_line();
    }
    let mut silent = original;
    silent.c_lflag &= !libc::ECHO;
    if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &silent) } != 0 {
        return read_plain_stdin_line();
    }
    let result = read_plain_stdin_line();
    unsafe {
        libc::tcsetattr(fd, libc::TCSAFLUSH, &original);
    }
    let _ = writeln!(io::stderr());
    result
}

#[cfg(not(unix))]
fn read_secret_line_tty() -> Result<String, ConfigError> {
    read_plain_stdin_line()
}

fn strip_line_ending(mut line: String) -> String {
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    line
}
