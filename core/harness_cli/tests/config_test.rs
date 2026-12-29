use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use harness_cli_core::config::{
    Config, ConfigError, config_path_from, load_or_bootstrap_with, resolve_config_path,
    DEFAULT_AGENT_RESPONSE_COLOR, DEFAULT_CONTEXT_WINDOW_TOKENS, DEFAULT_MAX_TOOL_OUTPUT_BYTES,
    DEFAULT_MAX_TOOL_ROUNDS, DEFAULT_MODEL, DEFAULT_NOTIFICATION_COLOR,
    DEFAULT_PYTHON_OUTPUT_CAP_BYTES, DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES,
    DEFAULT_PYTHON_TIMEOUT_SECONDS, DEFAULT_RESERVED_OUTPUT_TOKENS, DEFAULT_SAFETY_MARGIN_TOKENS,
    DEFAULT_TEXT_COLOR, DEFAULT_THINKING_TEXT_COLOR, DEFAULT_TOOL_CALL_COLOR,
};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "harness-cli-{label}-{}-{nanos}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn minimal_json() -> String {
    r#"{"baseUrl":"https://example.com/v1"}"#.to_owned()
}

fn with_field(field: &str, value: &str) -> String {
    format!(r#"{{"baseUrl":"https://example.com/v1","{field}":{value}}}"#)
}

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn defaults_are_applied() {
    let config = Config::parse_json(&minimal_json()).expect("valid minimal config");
    assert_eq!(config.api_token, "");
    assert_eq!(config.base_url, "https://example.com/v1");
    assert_eq!(config.model, DEFAULT_MODEL);
    assert_eq!(config.system_prompt, "");
    assert_eq!(config.context_window_tokens, DEFAULT_CONTEXT_WINDOW_TOKENS);
    assert_eq!(config.reserved_output_tokens, DEFAULT_RESERVED_OUTPUT_TOKENS);
    assert_eq!(config.safety_margin_tokens, DEFAULT_SAFETY_MARGIN_TOKENS);
    assert_eq!(config.max_tool_output_bytes, DEFAULT_MAX_TOOL_OUTPUT_BYTES);
    assert_eq!(config.max_tool_rounds, DEFAULT_MAX_TOOL_ROUNDS);
    assert_eq!(
        config.python_timeout_seconds,
        DEFAULT_PYTHON_TIMEOUT_SECONDS
    );
    assert_eq!(
        config.python_output_cap_bytes,
        DEFAULT_PYTHON_OUTPUT_CAP_BYTES
    );
    assert_eq!(
        config.python_stdout_truncation_bytes,
        DEFAULT_PYTHON_STDOUT_TRUNCATION_BYTES
    );
    let python = config.python_eval_config();
    assert_eq!(python.stdout_truncation_bytes, 256);
    assert_eq!(config.text_color, DEFAULT_TEXT_COLOR);
    assert_eq!(config.thinking_text_color, DEFAULT_THINKING_TEXT_COLOR);
    assert_eq!(config.tool_call_color, DEFAULT_TOOL_CALL_COLOR);
    assert_eq!(config.agent_response_color, DEFAULT_AGENT_RESPONSE_COLOR);
    assert_eq!(config.notification_color, DEFAULT_NOTIFICATION_COLOR);
}

#[test]
fn all_fields_override_defaults() {
    let json = r##"{
        "apiToken": "token-123",
        "baseUrl": "http://localhost:3000/v1",
        "model": "custom-model",
        "systemPrompt": "be brief",
        "contextWindowTokens": 65536,
        "reservedOutputTokens": 1024,
        "safetyMarginTokens": 32,
        "maxToolOutputBytes": 4096,
        "maxToolRounds": 4,
        "pythonTimeoutSeconds": 9,
        "pythonOutputCapBytes": 2048,
        "pythonStdoutTruncationBytes": 128,
        "textColor": "#AbCdEf",
        "thinkingTextColor": "#111111",
        "toolCallColor": "#222222",
        "agentResponseColor": "#333333",
        "notificationColor": "#444444"
    }"##;
    let config = Config::parse_json(json).expect("valid full config");
    assert_eq!(config.api_token, "token-123");
    assert_eq!(config.base_url, "http://localhost:3000/v1");
    assert_eq!(config.model, "custom-model");
    assert_eq!(config.system_prompt, "be brief");
    assert_eq!(config.context_window_tokens, 65536);
    assert_eq!(config.reserved_output_tokens, 1024);
    assert_eq!(config.safety_margin_tokens, 32);
    assert_eq!(config.max_tool_output_bytes, 4096);
    assert_eq!(config.max_tool_rounds, 4);
    assert_eq!(config.python_timeout_seconds, 9);
    assert_eq!(config.python_output_cap_bytes, 2048);
    assert_eq!(config.python_stdout_truncation_bytes, 128);
    let python = config.python_eval_config();
    assert_eq!(python.stdout_truncation_bytes, 128);
    assert_eq!(config.text_color, "#AbCdEf");
    assert_eq!(config.thinking_text_color, "#111111");
    assert_eq!(config.tool_call_color, "#222222");
    assert_eq!(config.agent_response_color, "#333333");
    assert_eq!(config.notification_color, "#444444");
}

#[test]
fn unknown_field_is_rejected() {
    let json = r#"{
        "baseUrl": "https://example.com/v1",
        "requestTimeoutMs": 1000
    }"#;
    let error = Config::parse_json(json).expect_err("unknown key rejected");
    assert!(error.message().contains("unknown field"));
    assert!(error.message().contains("requestTimeoutMs"));
}

#[test]
fn missing_required_base_url_is_rejected() {
    let error = Config::parse_json("{}").expect_err("missing baseUrl rejected");
    assert!(error.message().contains("baseUrl"));
}

#[test]
fn malformed_and_non_object_json_are_rejected() {
    let malformed = Config::parse_json("{not json").expect_err("malformed rejected");
    assert!(malformed.message().contains("invalid config"));
    let array = Config::parse_json("[]").expect_err("array rejected");
    assert!(array.message().contains("object"));
    let string = Config::parse_json("\"text\"").expect_err("string rejected");
    assert!(string.message().contains("object"));
}

#[test]
fn empty_token_is_allowed() {
    let absent = Config::parse_json(&minimal_json()).expect("absent token accepted");
    assert_eq!(absent.api_token, "");
    let explicit = Config::parse_json(
        r#"{"baseUrl":"http://localhost:3000/v1","apiToken":""}"#,
    )
    .expect("explicit empty token accepted");
    assert_eq!(explicit.api_token, "");
}

#[test]
fn invalid_tokens_are_rejected_without_leaking_value() {
    for token in [
        "secret token",
        " secret-token",
        "secret-token ",
        "secret-token\\n",
        "secret-token\\t",
        "secret-token\\r",
    ] {
        let json = format!(
            r#"{{"baseUrl":"https://example.com/v1","apiToken":"{token}"}}"#
        );
        let error = Config::parse_json(&json).expect_err("invalid token rejected");
        assert!(error.message().contains("api_token"));
        assert!(!error.message().contains("secret"));
    }
}

#[test]
fn invalid_urls_are_rejected() {
    let cases = [
        "",
        "example.com",
        "ftp://example.com",
        "https://",
        "https:///path",
        "https://user@example.com",
        "https://user:pass@example.com",
        "https://exa mple.com",
        "https://example.com:0",
        "https://example.com:70000",
        "https://example.com:abc",
        "https://example.com:",
    ];
    for base in cases {
        let json = format!(r#"{{"baseUrl":"{base}"}}"#);
        assert!(
            Config::parse_json(&json).is_err(),
            "url {base} should fail"
        );
    }
}

#[test]
fn valid_http_and_https_urls_are_accepted() {
    for base in [
        "http://localhost:3000/v1",
        "https://example.com/v1",
        "http://[::1]:3000/v1",
    ] {
        let json = format!(r#"{{"baseUrl":"{base}"}}"#);
        assert!(Config::parse_json(&json).is_ok(), "url {base} should pass");
    }
}

#[test]
fn model_must_be_bare_model_id() {
    for model in [
        "",
        "  ",
        "provider/model",
        "with space",
        " lead",
        "trail ",
        "tab\\tmodel",
    ] {
        let json = format!(
            r#"{{"baseUrl":"https://example.com/v1","model":"{model}"}}"#
        );
        assert!(
            Config::parse_json(&json).is_err(),
            "model {model} should fail"
        );
    }
    for model in ["minicpm5-2b", "custom-model"] {
        let json = format!(
            r#"{{"baseUrl":"https://example.com/v1","model":"{model}"}}"#
        );
        assert!(
            Config::parse_json(&json).is_ok(),
            "model {model} should pass"
        );
    }
}

#[test]
fn invalid_colors_are_rejected_with_field_name() {
    for field in [
        "textColor",
        "thinkingTextColor",
        "toolCallColor",
        "agentResponseColor",
        "notificationColor",
    ] {
        for color in [
            "#fff",
            "ffffff",
            "#gg0000",
            "#12345",
            "#1234567",
            "",
            " #ffffff",
            "#ffffff ",
        ] {
            let json = with_field(field, &format!("\"{color}\""));
            let error = Config::parse_json(&json).expect_err("invalid color rejected");
            assert_eq!(
                error.message(),
                format!("invalid config: {field} must be #RRGGBB")
            );
        }
        let valid = with_field(field, "\"#AbCdEf\"");
        let config = Config::parse_json(&valid).expect("valid mixed-case color");
        match field {
            "textColor" => assert_eq!(config.text_color, "#AbCdEf"),
            "thinkingTextColor" => assert_eq!(config.thinking_text_color, "#AbCdEf"),
            "toolCallColor" => assert_eq!(config.tool_call_color, "#AbCdEf"),
            "agentResponseColor" => assert_eq!(config.agent_response_color, "#AbCdEf"),
            _ => assert_eq!(config.notification_color, "#AbCdEf"),
        }
    }
}

#[test]
fn custom_colors_parse_and_serialize() {
    let temp = TempDir::new("custom-colors");
    let config_path = temp.path().join("config.json");
    let json = r##"{
        "baseUrl": "https://example.com/v1",
        "textColor": "#010203",
        "thinkingTextColor": "#040506",
        "toolCallColor": "#070809",
        "agentResponseColor": "#0a0b0c",
        "notificationColor": "#0d0e0f"
    }"##;
    let config = Config::parse_json(json)
        .expect("valid custom colors")
        .validate()
        .expect("valid config");
    Config::write_atomic(&config_path, &config).expect("write config");
    let value: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&config_path).expect("read written config"),
    )
    .expect("valid written json");
    let object = value.as_object().expect("object");
    assert_eq!(object["textColor"], "#010203");
    assert_eq!(object["thinkingTextColor"], "#040506");
    assert_eq!(object["toolCallColor"], "#070809");
    assert_eq!(object["agentResponseColor"], "#0a0b0c");
    assert_eq!(object["notificationColor"], "#0d0e0f");
    let reloaded = Config::load_from_path(&config_path).expect("reload config");
    assert_eq!(reloaded, config);
}

#[test]
fn zero_python_stdout_truncation_is_rejected_with_message() {
    let json = with_field("pythonStdoutTruncationBytes", "0");
    let error = Config::parse_json(&json).expect_err("zero truncation rejected");
    assert_eq!(
        error.message(),
        "invalid config: pythonStdoutTruncationBytes must be greater than zero"
    );
}

#[test]
fn zero_limits_are_rejected() {
    for field in [
        "contextWindowTokens",
        "reservedOutputTokens",
        "safetyMarginTokens",
        "maxToolOutputBytes",
        "maxToolRounds",
        "pythonTimeoutSeconds",
        "pythonOutputCapBytes",
        "pythonStdoutTruncationBytes",
    ] {
        let json = with_field(field, "0");
        assert!(
            Config::parse_json(&json).is_err(),
            "field {field}=0 should fail"
        );
    }
}

#[test]
fn numeric_fields_reject_non_integers() {
    for field in [
        "contextWindowTokens",
        "reservedOutputTokens",
        "safetyMarginTokens",
        "maxToolOutputBytes",
        "maxToolRounds",
        "pythonTimeoutSeconds",
        "pythonOutputCapBytes",
        "pythonStdoutTruncationBytes",
    ] {
        for value in ["-1", "1.5", "\"many\"", "null", "true"] {
            let json = with_field(field, value);
            assert!(
                Config::parse_json(&json).is_err(),
                "field {field}={value} should fail"
            );
        }
    }
}

#[test]
fn budget_invariants_are_enforced() {
    let window_equals_reserved = r#"{
        "baseUrl": "https://example.com/v1",
        "contextWindowTokens": 8192,
        "reservedOutputTokens": 8192
    }"#;
    assert!(Config::parse_json(window_equals_reserved).is_err());
    let margin_overflows = r#"{
        "baseUrl": "https://example.com/v1",
        "contextWindowTokens": 100,
        "reservedOutputTokens": 50,
        "safetyMarginTokens": 50
    }"#;
    assert!(Config::parse_json(margin_overflows).is_err());
}

#[test]
fn budget_validation_messages_match_framework_invariants() {
    let cases = [
        (
            r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":0}"#,
            "invalid context budget field context_window_tokens: must be greater than zero",
        ),
        (
            r#"{"baseUrl":"https://example.com/v1","reservedOutputTokens":0}"#,
            "invalid context budget field reserved_output_tokens: must be greater than zero",
        ),
        (
            r#"{"baseUrl":"https://example.com/v1","maxToolOutputBytes":0}"#,
            "invalid context budget field max_tool_output_bytes: must be greater than zero",
        ),
        (
            r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":100,"reservedOutputTokens":60,"safetyMarginTokens":40}"#,
            "invalid context budget field context_window_tokens: must exceed reserved_output_tokens plus safety_margin_tokens",
        ),
        (
            r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":100,"reservedOutputTokens":50,"safetyMarginTokens":50}"#,
            "invalid context budget field context_window_tokens: must exceed reserved_output_tokens plus safety_margin_tokens",
        ),
        (
            r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":18446744073709551615,"reservedOutputTokens":18446744073709551615,"safetyMarginTokens":1}"#,
            "invalid context budget field safety_margin_tokens: reserved_output_tokens plus safety_margin_tokens overflows",
        ),
    ];
    for (json, expected) in cases {
        let error = Config::parse_json(json).expect_err("budget invariant must fail");
        assert!(
            error.message().contains(expected),
            "json {json} produced {:?}",
            error.message()
        );
    }
    let smallest_valid = r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":100,"reservedOutputTokens":50,"safetyMarginTokens":49,"maxToolOutputBytes":1}"#;
    let config = Config::parse_json(smallest_valid).expect("budget with one prompt token is valid");
    assert_eq!(config.context_window_tokens, 100);
    assert_eq!(config.reserved_output_tokens, 50);
    assert_eq!(config.safety_margin_tokens, 49);
    assert_eq!(config.max_tool_output_bytes, 1);
}

#[test]
fn string_fields_reject_non_strings() {
    for field in [
        "apiToken",
        "baseUrl",
        "model",
        "systemPrompt",
        "textColor",
        "thinkingTextColor",
        "toolCallColor",
        "agentResponseColor",
        "notificationColor",
    ] {
        let json = with_field(field, "123");
        assert!(
            Config::parse_json(&json).is_err(),
            "field {field} should reject number"
        );
    }
}

#[test]
fn write_atomic_creates_parents_writes_full_config_and_sets_0600() {
    let temp = TempDir::new("write-atomic");
    let config_path = temp.path().join("nested").join("harness").join("config.json");
    let config = Config::with_required(
        "token-xyz".to_owned(),
        "http://localhost:3000/v1".to_owned(),
    )
    .validate()
    .expect("valid config");
    Config::write_atomic(&config_path, &config).expect("write config");
    assert_eq!(mode_of(&config_path), 0o600);
    let reloaded = Config::load_from_path(&config_path).expect("reload");
    assert_eq!(reloaded, config);
    let contents = fs::read_to_string(&config_path).expect("read written config");
    assert!(contents.ends_with('\n'));
    let value: serde_json::Value = serde_json::from_str(&contents).expect("valid written json");
    let object = value.as_object().expect("object");
    assert_eq!(object.len(), 17);
    for key in [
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
        "notificationColor",
    ] {
        assert!(object.contains_key(key), "missing key {key}");
    }
    let parent_entries: Vec<String> = fs::read_dir(config_path.parent().expect("parent"))
        .expect("read parent")
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(parent_entries, vec!["config.json".to_owned()]);
}

#[test]
fn config_path_uses_xdg_then_home_fallback() {
    let xdg_path = config_path_from(Some(Path::new("/tmp/xdg")), Some(Path::new("/home/user")))
        .expect("xdg path");
    assert_eq!(xdg_path, PathBuf::from("/tmp/xdg/harness/config.json"));

    let home_path = config_path_from(None, Some(Path::new("/home/user"))).expect("home path");
    assert_eq!(
        home_path,
        PathBuf::from("/home/user/.config/harness/config.json")
    );

    let empty_xdg = config_path_from(Some(Path::new("")), Some(Path::new("/home/user")))
        .expect("empty xdg falls back");
    assert_eq!(
        empty_xdg,
        PathBuf::from("/home/user/.config/harness/config.json")
    );

    assert!(config_path_from(None, None).is_err());
    assert!(config_path_from(Some(Path::new("")), Some(Path::new(""))).is_err());
    assert!(config_path_from(None, Some(Path::new(""))).is_err());
}

#[test]
fn resolve_config_path_returns_canonical_absolute_path() {
    let temp = TempDir::new("resolve-config-path");
    let directory = temp.path().join("nested");
    fs::create_dir_all(&directory).expect("create nested");
    let config_path = directory.join("config.json");
    fs::write(&config_path, minimal_json()).expect("write config");
    let unresolved = directory
        .join(".")
        .join("..")
        .join("nested")
        .join("config.json");
    let resolved = resolve_config_path(&unresolved).expect("resolve config path");
    assert!(resolved.is_absolute());
    assert_eq!(
        resolved,
        fs::canonicalize(&config_path).expect("canonical path")
    );
}

#[test]
fn resolve_config_path_reports_missing_path() {
    let temp = TempDir::new("resolve-missing-config-path");
    let missing = temp.path().join("missing.json");
    let error = resolve_config_path(&missing).expect_err("missing path fails");
    assert!(error.message().contains("resolve config path"));
    assert!(error.message().contains("missing.json"));
}

#[test]
fn bootstrap_empty_token_writes_0600_file_and_returns_config() {
    let temp = TempDir::new("bootstrap-empty-token");
    let config_path = temp
        .path()
        .join("nested")
        .join("harness")
        .join("config.json");
    let mut prompt = Vec::new();
    let inputs = ["".to_owned(), "http://localhost:3000/v1".to_owned()];
    let mut cursor = 0usize;
    let mut secret_flags = Vec::new();
    let config = load_or_bootstrap_with(&config_path, &mut prompt, |secret| {
        secret_flags.push(secret);
        let value = inputs[cursor].clone();
        cursor += 1;
        Ok(value)
    })
    .expect("bootstrap succeeds");
    assert_eq!(config.api_token, "");
    assert_eq!(config.base_url, "http://localhost:3000/v1");
    assert_eq!(config.model, DEFAULT_MODEL);
    assert_eq!(secret_flags, vec![true, false]);
    assert_eq!(
        String::from_utf8(prompt).expect("utf8 prompt"),
        "apiToken (optional): baseUrl: "
    );
    assert_eq!(mode_of(&config_path), 0o600);
    let reloaded = Config::load_from_path(&config_path).expect("reload");
    assert_eq!(reloaded, config);
}

#[test]
fn bootstrap_with_token_writes_config() {
    let temp = TempDir::new("bootstrap-token");
    let config_path = temp.path().join("config.json");
    let mut prompt = Vec::new();
    let inputs = ["token-123".to_owned(), "https://example.com/v1".to_owned()];
    let mut cursor = 0usize;
    let config = load_or_bootstrap_with(&config_path, &mut prompt, |_| {
        let value = inputs[cursor].clone();
        cursor += 1;
        Ok(value)
    })
    .expect("bootstrap succeeds");
    assert_eq!(config.api_token, "token-123");
    assert_eq!(config.base_url, "https://example.com/v1");
    assert_eq!(mode_of(&config_path), 0o600);
    let written: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(&config_path).expect("read written config"),
    )
    .expect("valid written json");
    let object = written.as_object().expect("object");
    assert_eq!(object["textColor"], DEFAULT_TEXT_COLOR);
    assert_eq!(object["thinkingTextColor"], DEFAULT_THINKING_TEXT_COLOR);
    assert_eq!(object["toolCallColor"], DEFAULT_TOOL_CALL_COLOR);
    assert_eq!(object["agentResponseColor"], DEFAULT_AGENT_RESPONSE_COLOR);
    assert_eq!(object["notificationColor"], DEFAULT_NOTIFICATION_COLOR);
}

#[test]
fn existing_config_is_loaded_without_reprompt() {
    let temp = TempDir::new("existing");
    let config_path = temp.path().join("config.json");
    fs::write(&config_path, minimal_json()).expect("write config");
    let mut prompt = Vec::new();
    let config = load_or_bootstrap_with(&config_path, &mut prompt, |_| {
        panic!("must not prompt when config exists");
    })
    .expect("load existing");
    assert_eq!(config.base_url, "https://example.com/v1");
    assert_eq!(config.text_color, DEFAULT_TEXT_COLOR);
    assert_eq!(config.thinking_text_color, DEFAULT_THINKING_TEXT_COLOR);
    assert_eq!(config.tool_call_color, DEFAULT_TOOL_CALL_COLOR);
    assert_eq!(config.agent_response_color, DEFAULT_AGENT_RESPONSE_COLOR);
    assert_eq!(config.notification_color, DEFAULT_NOTIFICATION_COLOR);
    assert!(prompt.is_empty());
}

#[test]
fn malformed_existing_config_fails_without_reprompt() {
    let temp = TempDir::new("malformed");
    let config_path = temp.path().join("config.json");
    fs::write(&config_path, b"{not json").expect("write malformed config");
    let mut prompt = Vec::new();
    let error = load_or_bootstrap_with(&config_path, &mut prompt, |_| {
        panic!("must not prompt on malformed config");
    })
    .expect_err("malformed config rejected");
    assert!(error.message().contains("invalid config"));
    assert!(prompt.is_empty());
    assert_eq!(fs::read(&config_path).expect("unchanged"), b"{not json");
}

#[test]
fn bootstrap_invalid_input_fails_without_writing_file() {
    let temp = TempDir::new("invalid-bootstrap");
    let config_path = temp.path().join("bad-url.json");
    let mut prompt = Vec::new();
    let lines = ["tok".to_owned(), "ftp://example.com".to_owned()];
    let mut index = 0usize;
    let result: Result<Config, ConfigError> =
        load_or_bootstrap_with(&config_path, &mut prompt, |_| {
            let value = lines[index].clone();
            index += 1;
            Ok(value)
        });
    assert!(result.is_err());
    assert!(!config_path.exists());

    let bad_token_path = temp.path().join("bad-token.json");
    let mut prompt = Vec::new();
    let lines = ["tok en".to_owned(), "https://example.com/v1".to_owned()];
    let mut index = 0usize;
    let result: Result<Config, ConfigError> =
        load_or_bootstrap_with(&bad_token_path, &mut prompt, |_| {
            let value = lines[index].clone();
            index += 1;
            Ok(value)
        });
    assert!(result.is_err());
    assert!(!bad_token_path.exists());
}

#[test]
fn bootstrap_non_not_found_read_error_does_not_prompt_or_write() {
    let temp = TempDir::new("read-error");
    let directory_path = temp.path().join("config-dir");
    fs::create_dir_all(&directory_path).expect("create directory");
    let mut prompt = Vec::new();
    let error = load_or_bootstrap_with(&directory_path, &mut prompt, |_| {
        panic!("must not prompt on read error");
    })
    .expect_err("directory read error");
    assert!(error.message().contains("read config"));
    assert!(prompt.is_empty());
    assert!(directory_path.is_dir());
}

#[test]
fn debug_output_redacts_token() {
    let config = Config::with_required(
        "super-secret-token".to_owned(),
        "https://example.com/v1".to_owned(),
    )
    .validate()
    .expect("valid config");
    let debug = format!("{config:?}");
    assert!(!debug.contains("super-secret-token"));
    assert!(debug.contains("<redacted>"));
}
