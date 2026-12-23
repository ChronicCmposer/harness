use std::env;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use framework_core::{AgentError, EndpointConfig, ModelOptions};
use python_eval_config::PythonEvalConfig;
use serde::ser::{Serialize, SerializeStruct, Serializer};
use serde_json::{Map, Value};

pub const DEFAULT_MODEL: &str = "minicpm5-2b";
pub const DEFAULT_CONTEXT_WINDOW_TOKENS: usize = 131_072;
pub const DEFAULT_RESERVED_OUTPUT_TOKENS: usize = 8_192;
pub const DEFAULT_SAFETY_MARGIN_TOKENS: usize = 64;
pub const DEFAULT_MAX_TOOL_OUTPUT_BYTES: usize = 16_384;
pub const DEFAULT_MAX_TOOL_ROUNDS: usize = 16;
pub const DEFAULT_PYTHON_TIMEOUT_SECONDS: u64 = 5;
pub const DEFAULT_PYTHON_OUTPUT_CAP_BYTES: usize = 16_384;
pub const DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES: usize = 256;
pub const DEFAULT_TEXT_COLOR: &str = "#ffffff";
pub const DEFAULT_THINKING_TEXT_COLOR: &str = "#b0b0b0";
pub const DEFAULT_TOOL_CALL_COLOR: &str = "#ffffff";
pub const DEFAULT_AGENT_RESPONSE_COLOR: &str = "#ffffff";

const CONFIG_FIELDS: &[&str] = &[
    "apiToken",
    "baseUrl",
    "model",
    "systemPrompt",
    "contextWindowTokens",
    "reservedOutputTokens",
    "safetyMarginTokens",
    "maxToolOutputBytes",
    "maxToolRounds",
    "pythonTimeoutSeconds",
    "pythonOutputCapBytes",
    "pythonStdoutTruncationBytes",
    "textColor",
    "thinkingTextColor",
    "toolCallColor",
    "agentResponseColor",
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
            .finish()
    }
}

impl Serialize for Config {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("Config", 16)?;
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
        state.end()
    }
}

impl Config {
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
            python_timeout_seconds: DEFAULT_PYTHON_TIMEOUT_SECONDS,
            python_output_cap_bytes: DEFAULT_PYTHON_OUTPUT_CAP_BYTES,
            python_stdout_truncation_bytes: DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES,
            text_color: DEFAULT_TEXT_COLOR.to_owned(),
            thinking_text_color: DEFAULT_THINKING_TEXT_COLOR.to_owned(),
            tool_call_color: DEFAULT_TOOL_CALL_COLOR.to_owned(),
            agent_response_color: DEFAULT_AGENT_RESPONSE_COLOR.to_owned(),
        }
    }

    pub fn parse_json(input: &str) -> Result<Self, ConfigError> {
        let object = parse_object(input)?;
        let config = Self {
            api_token: optional_string(&object, "apiToken", "")?,
            base_url: required_string(&object, "baseUrl")?,
            model: optional_string(&object, "model", DEFAULT_MODEL)?,
            system_prompt: optional_string(&object, "systemPrompt", "")?,
            context_window_tokens: optional_usize(
                &object,
                "contextWindowTokens",
                DEFAULT_CONTEXT_WINDOW_TOKENS,
            )?,
            reserved_output_tokens: optional_usize(
                &object,
                "reservedOutputTokens",
                DEFAULT_RESERVED_OUTPUT_TOKENS,
            )?,
            safety_margin_tokens: optional_usize(
                &object,
                "safetyMarginTokens",
                DEFAULT_SAFETY_MARGIN_TOKENS,
            )?,
            max_tool_output_bytes: optional_usize(
                &object,
                "maxToolOutputBytes",
                DEFAULT_MAX_TOOL_OUTPUT_BYTES,
            )?,
            max_tool_rounds: optional_usize(&object, "maxToolRounds", DEFAULT_MAX_TOOL_ROUNDS)?,
            python_timeout_seconds: optional_u64(
                &object,
                "pythonTimeoutSeconds",
                DEFAULT_PYTHON_TIMEOUT_SECONDS,
            )?,
            python_output_cap_bytes: optional_usize(
                &object,
                "pythonOutputCapBytes",
                DEFAULT_PYTHON_OUTPUT_CAP_BYTES,
            )?,
            python_stdout_truncation_bytes: optional_usize(
                &object,
                "pythonStdoutTruncationBytes",
                DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES,
            )?,
            text_color: optional_string(&object, "textColor", DEFAULT_TEXT_COLOR)?,
            thinking_text_color: optional_string(
                &object,
                "thinkingTextColor",
                DEFAULT_THINKING_TEXT_COLOR,
            )?,
            tool_call_color: optional_string(&object, "toolCallColor", DEFAULT_TOOL_CALL_COLOR)?,
            agent_response_color: optional_string(
                &object,
                "agentResponseColor",
                DEFAULT_AGENT_RESPONSE_COLOR,
            )?,
        };
        config.validate()
    }

    pub fn validate(self) -> Result<Self, ConfigError> {
        EndpointConfig::new(self.base_url.clone(), self.api_token.clone())
            .validate()
            .map_err(invalid_framework_error)?;
        validate_base_url_authority(&self.base_url)?;
        validate_model(&self.model)?;
        validate_color(&self.text_color, "textColor")?;
        validate_color(&self.thinking_text_color, "thinkingTextColor")?;
        validate_color(&self.tool_call_color, "toolCallColor")?;
        validate_color(&self.agent_response_color, "agentResponseColor")?;
        if self.safety_margin_tokens == 0 {
            return Err(ConfigError::new(
                "invalid config: safetyMarginTokens must be greater than zero",
            ));
        }
        if self.max_tool_rounds == 0 {
            return Err(ConfigError::new(
                "invalid config: maxToolRounds must be greater than zero",
            ));
        }
        let python = self.python_eval_config();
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
        validate_context_budget(&self)?;
        Ok(self)
    }

    pub fn python_eval_config(&self) -> PythonEvalConfig {
        PythonEvalConfig::new(
            Duration::from_secs(self.python_timeout_seconds),
            self.python_output_cap_bytes,
        )
        .with_stdout_truncation_bytes(self.python_stdout_truncation_bytes)
    }

    pub fn load_from_path(path: &Path) -> Result<Self, ConfigError> {
        let contents = fs::read_to_string(path)
            .map_err(|error| ConfigError::new(format!("read config {}: {error}", path.display())))?;
        Self::parse_json(&contents)
    }

    pub fn write_atomic(path: &Path, config: &Self) -> Result<(), ConfigError> {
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
        let mut json = serde_json::to_string_pretty(config)
            .map_err(|error| ConfigError::new(format!("encode config: {error}")))?;
        json.push('\n');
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
        if let Err(error) = write_temp_file(&temp_path, json.as_bytes()) {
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
}

fn parse_object(input: &str) -> Result<Map<String, Value>, ConfigError> {
    let value: Value = serde_json::from_str(input)
        .map_err(|error| ConfigError::new(format!("invalid config: {error}")))?;
    let Value::Object(object) = value else {
        return Err(ConfigError::new(
            "invalid config: top-level value must be an object",
        ));
    };
    if let Some(key) = object
        .keys()
        .find(|key| !CONFIG_FIELDS.contains(&key.as_str()))
    {
        return Err(ConfigError::new(format!(
            "invalid config: unknown field '{key}'"
        )));
    }
    Ok(object)
}

fn required_string(object: &Map<String, Value>, key: &str) -> Result<String, ConfigError> {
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

fn optional_string(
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

fn optional_u64(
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

fn optional_usize(
    object: &Map<String, Value>,
    key: &str,
    default: usize,
) -> Result<usize, ConfigError> {
    let value = optional_u64(object, key, default as u64)?;
    usize::try_from(value)
        .map_err(|_| ConfigError::new(format!("invalid config: {key} is out of range")))
}

fn validate_context_budget(config: &Config) -> Result<(), ConfigError> {
    if config.context_window_tokens == 0 {
        return Err(invalid_budget(
            "context_window_tokens",
            "must be greater than zero",
        ));
    }
    if config.reserved_output_tokens == 0 {
        return Err(invalid_budget(
            "reserved_output_tokens",
            "must be greater than zero",
        ));
    }
    if config.max_tool_output_bytes == 0 {
        return Err(invalid_budget(
            "max_tool_output_bytes",
            "must be greater than zero",
        ));
    }
    let reserved_and_margin = config
        .reserved_output_tokens
        .checked_add(config.safety_margin_tokens)
        .ok_or_else(|| {
            invalid_budget(
                "safety_margin_tokens",
                "reserved_output_tokens plus safety_margin_tokens overflows",
            )
        })?;
    if reserved_and_margin >= config.context_window_tokens {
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

fn validate_model(model: &str) -> Result<(), ConfigError> {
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

fn validate_color(value: &str, field: &str) -> Result<(), ConfigError> {
    let bytes = value.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' || !bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        return Err(ConfigError::new(format!(
            "invalid config: {field} must be #RRGGBB"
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

pub fn config_path_from(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, ConfigError> {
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
    Ok(base.join("harness").join("config.json"))
}

pub fn config_path() -> Result<PathBuf, ConfigError> {
    let xdg = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = env::var_os("HOME").map(PathBuf::from);
    config_path_from(xdg.as_deref(), home.as_deref())
}

pub fn resolve_config_path(path: &Path) -> Result<PathBuf, ConfigError> {
    fs::canonicalize(path).map_err(|error| {
        ConfigError::new(format!("resolve config path {}: {error}", path.display()))
    })
}

pub fn load_or_bootstrap_with<W, F>(
    path: &Path,
    prompt: &mut W,
    mut read_line: F,
) -> Result<Config, ConfigError>
where
    W: Write,
    F: FnMut(bool) -> Result<String, ConfigError>,
{
    match fs::read_to_string(path) {
        Ok(contents) => return Config::parse_json(&contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(ConfigError::new(format!(
                "read config {}: {error}",
                path.display()
            )))
        }
    }

    write_prompt(prompt, b"apiToken (optional): ")?;
    let api_token = read_line(true)?;
    write_prompt(prompt, b"baseUrl: ")?;
    let base_url = read_line(false)?;

    let config = Config::with_required(api_token, base_url).validate()?;
    Config::write_atomic(path, &config)?;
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

pub fn load_or_bootstrap_from_env() -> Result<Config, ConfigError> {
    let path = config_path()?;
    let stderr = io::stderr();
    let mut prompt = stderr.lock();
    load_or_bootstrap_with(&path, &mut prompt, read_line_from_stdin)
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
