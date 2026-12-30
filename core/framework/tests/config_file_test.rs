use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use framework::config_file::{
    CommonConfig, ConfigError, config_path_from, config_path_with_override_from,
    load_or_bootstrap_tty_with, load_or_bootstrap_with, write_atomic,
    DEFAULT_AGENT_RESPONSE_COLOR, DEFAULT_CONTEXT_WINDOW_TOKENS, DEFAULT_MAX_TOOL_OUTPUT_BYTES,
    DEFAULT_MAX_TOOL_ROUNDS, DEFAULT_MODEL, DEFAULT_NOTIFICATION_COLOR,
    DEFAULT_RESERVED_OUTPUT_TOKENS, DEFAULT_SAFETY_MARGIN_TOKENS, DEFAULT_TEXT_COLOR,
    DEFAULT_THINKING_TEXT_COLOR, DEFAULT_TOOL_CALL_COLOR,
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
            "framework-config-file-{label}-{}-{nanos}-{id}",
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
    let config = CommonConfig::parse_json(&minimal_json()).expect("valid minimal config");
    assert_eq!(config.api_token, "");
    assert_eq!(config.base_url, "https://example.com/v1");
    assert_eq!(config.model, DEFAULT_MODEL);
    assert_eq!(config.system_prompt, "");
    assert_eq!(config.context_window_tokens, DEFAULT_CONTEXT_WINDOW_TOKENS);
    assert_eq!(config.reserved_output_tokens, DEFAULT_RESERVED_OUTPUT_TOKENS);
    assert_eq!(config.safety_margin_tokens, DEFAULT_SAFETY_MARGIN_TOKENS);
    assert_eq!(config.max_tool_output_bytes, DEFAULT_MAX_TOOL_OUTPUT_BYTES);
    assert_eq!(config.max_tool_rounds, DEFAULT_MAX_TOOL_ROUNDS);
    assert_eq!(config.text_color, DEFAULT_TEXT_COLOR);
    assert_eq!(config.thinking_text_color, DEFAULT_THINKING_TEXT_COLOR);
    assert_eq!(config.tool_call_color, DEFAULT_TOOL_CALL_COLOR);
    assert_eq!(config.agent_response_color, DEFAULT_AGENT_RESPONSE_COLOR);
    assert_eq!(config.notification_color, DEFAULT_NOTIFICATION_COLOR);
}

#[test]
fn all_common_fields_override_defaults() {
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
        "textColor": "#AbCdEf",
        "thinkingTextColor": "#111111",
        "toolCallColor": "#222222",
        "agentResponseColor": "#333333",
        "notificationColor": "#444444"
    }"##;
    let config = CommonConfig::parse_json(json).expect("valid full config");
    assert_eq!(config.api_token, "token-123");
    assert_eq!(config.base_url, "http://localhost:3000/v1");
    assert_eq!(config.model, "custom-model");
    assert_eq!(config.system_prompt, "be brief");
    assert_eq!(config.context_window_tokens, 65536);
    assert_eq!(config.reserved_output_tokens, 1024);
    assert_eq!(config.safety_margin_tokens, 32);
    assert_eq!(config.max_tool_output_bytes, 4096);
    assert_eq!(config.max_tool_rounds, 4);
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
    let error = CommonConfig::parse_json(json).expect_err("unknown key rejected");
    assert!(error.message().contains("unknown field"));
    assert!(error.message().contains("requestTimeoutMs"));
}

#[test]
fn harness_specific_fields_are_rejected_without_extension_allowlist() {
    for field in [
        "pythonTimeoutSeconds",
        "pythonOutputCapBytes",
        "pythonStdoutTruncationBytes",
    ] {
        let json = with_field(field, "5");
        let error = CommonConfig::parse_json(&json).expect_err("harness field rejected");
        assert!(error.message().contains("unknown field"));
        assert!(error.message().contains(field));
    }
    let allowed = r#"{
        "baseUrl": "https://example.com/v1",
        "pythonTimeoutSeconds": 5
    }"#;
    let config = CommonConfig::parse_json_with_extensions(allowed, &["pythonTimeoutSeconds"])
        .expect("extension allowlist accepts host field");
    assert_eq!(config.base_url, "https://example.com/v1");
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
            let error = CommonConfig::parse_json(&json).expect_err("invalid color rejected");
            assert_eq!(
                error.message(),
                format!("invalid config: {field} must be #RRGGBB")
            );
        }
    }
    for field in [
        "textColor",
        "thinkingTextColor",
        "toolCallColor",
        "agentResponseColor",
        "notificationColor",
    ] {
        let json = with_field(field, "\"#AbCdEf\"");
        let config = CommonConfig::parse_json(&json).expect("valid mixed-case color");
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
fn custom_colors_serialize_and_roundtrip() {
    let json = r##"{
        "baseUrl": "https://example.com/v1",
        "textColor": "#010203",
        "thinkingTextColor": "#040506",
        "toolCallColor": "#070809",
        "agentResponseColor": "#0a0b0c",
        "notificationColor": "#0d0e0f"
    }"##;
    let config = CommonConfig::parse_json(json).expect("valid custom colors");
    let serialized = config.to_json().expect("serialize config");
    let value: serde_json::Value = serde_json::from_str(&serialized).expect("valid json");
    let object = value.as_object().expect("object");
    assert_eq!(object.len(), 14);
    assert_eq!(object["textColor"], "#010203");
    assert_eq!(object["thinkingTextColor"], "#040506");
    assert_eq!(object["toolCallColor"], "#070809");
    assert_eq!(object["agentResponseColor"], "#0a0b0c");
    assert_eq!(object["notificationColor"], "#0d0e0f");
    let reloaded = CommonConfig::parse_json(&serialized).expect("reload config");
    assert_eq!(reloaded, config);
}

#[test]
fn missing_required_base_url_is_rejected() {
    let error = CommonConfig::parse_json("{}").expect_err("missing baseUrl rejected");
    assert!(error.message().contains("baseUrl"));
}

#[test]
fn malformed_and_non_object_json_are_rejected() {
    let malformed = CommonConfig::parse_json("{not json").expect_err("malformed rejected");
    assert!(malformed.message().contains("invalid config"));
    let array = CommonConfig::parse_json("[]").expect_err("array rejected");
    assert!(array.message().contains("object"));
    let string = CommonConfig::parse_json("\"text\"").expect_err("string rejected");
    assert!(string.message().contains("object"));
}

#[test]
fn field_types_are_validated() {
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
            CommonConfig::parse_json(&json).is_err(),
            "field {field} should reject number"
        );
    }
    for field in [
        "contextWindowTokens",
        "reservedOutputTokens",
        "safetyMarginTokens",
        "maxToolOutputBytes",
        "maxToolRounds",
    ] {
        for value in ["-1", "1.5", "\"many\"", "null", "true"] {
            let json = with_field(field, value);
            assert!(
                CommonConfig::parse_json(&json).is_err(),
                "field {field}={value} should fail"
            );
        }
    }
}

#[test]
fn token_and_endpoint_boundaries_are_enforced_without_leaking_values() {
    let absent = CommonConfig::parse_json(&minimal_json()).expect("absent token accepted");
    assert_eq!(absent.api_token, "");
    let explicit = CommonConfig::parse_json(
        r#"{"baseUrl":"http://localhost:3000/v1","apiToken":""}"#,
    )
    .expect("explicit empty token accepted");
    assert_eq!(explicit.api_token, "");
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
        let error = CommonConfig::parse_json(&json).expect_err("invalid token rejected");
        assert!(error.message().contains("api_token"));
        assert!(!error.message().contains("secret"));
    }
    for base in [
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
    ] {
        let json = format!(r#"{{"baseUrl":"{base}"}}"#);
        assert!(
            CommonConfig::parse_json(&json).is_err(),
            "url {base} should fail"
        );
    }
    for base in [
        "http://localhost:3000/v1",
        "https://example.com/v1",
        "http://[::1]:3000/v1",
    ] {
        let json = format!(r#"{{"baseUrl":"{base}"}}"#);
        assert!(
            CommonConfig::parse_json(&json).is_ok(),
            "url {base} should pass"
        );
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
            CommonConfig::parse_json(&json).is_err(),
            "model {model} should fail"
        );
    }
    for model in ["minicpm5-2b", "custom-model"] {
        let json = format!(
            r#"{{"baseUrl":"https://example.com/v1","model":"{model}"}}"#
        );
        assert!(
            CommonConfig::parse_json(&json).is_ok(),
            "model {model} should pass"
        );
    }
}

#[test]
fn zero_limits_and_budget_invariants_are_rejected() {
    for field in [
        "contextWindowTokens",
        "reservedOutputTokens",
        "safetyMarginTokens",
        "maxToolOutputBytes",
        "maxToolRounds",
    ] {
        let json = with_field(field, "0");
        assert!(
            CommonConfig::parse_json(&json).is_err(),
            "field {field}=0 should fail"
        );
    }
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
            r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":100,"reservedOutputTokens":50,"safetyMarginTokens":50}"#,
            "invalid context budget field context_window_tokens: must exceed reserved_output_tokens plus safety_margin_tokens",
        ),
        (
            r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":18446744073709551615,"reservedOutputTokens":18446744073709551615,"safetyMarginTokens":1}"#,
            "invalid context budget field safety_margin_tokens: reserved_output_tokens plus safety_margin_tokens overflows",
        ),
    ];
    for (json, expected) in cases {
        let error = CommonConfig::parse_json(json).expect_err("budget invariant must fail");
        assert!(error.message().contains(expected), "{:?}", error.message());
    }
    let smallest_valid = r#"{"baseUrl":"https://example.com/v1","contextWindowTokens":100,"reservedOutputTokens":50,"safetyMarginTokens":49,"maxToolOutputBytes":1}"#;
    let config = CommonConfig::parse_json(smallest_valid).expect("one prompt token valid");
    assert_eq!(config.context_window_tokens, 100);
    assert_eq!(config.reserved_output_tokens, 50);
    assert_eq!(config.safety_margin_tokens, 49);
    assert_eq!(config.max_tool_output_bytes, 1);
}

#[test]
fn config_paths_use_app_directory_and_xdg_home_fallback() {
    let xdg_path = config_path_from(
        "hue-lights",
        Some(Path::new("/tmp/xdg")),
        Some(Path::new("/home/user")),
    )
    .expect("xdg path");
    assert_eq!(xdg_path, PathBuf::from("/tmp/xdg/hue-lights/config.json"));
    let harness_path = config_path_from(
        "harness",
        Some(Path::new("/tmp/xdg")),
        Some(Path::new("/home/user")),
    )
    .expect("harness path");
    assert_eq!(
        harness_path,
        PathBuf::from("/tmp/xdg/harness/config.json")
    );
    let home_path = config_path_from("hue-lights", None, Some(Path::new("/home/user")))
        .expect("home path");
    assert_eq!(
        home_path,
        PathBuf::from("/home/user/.config/hue-lights/config.json")
    );
    let empty_xdg = config_path_from(
        "hue-lights",
        Some(Path::new("")),
        Some(Path::new("/home/user")),
    )
    .expect("empty xdg falls back");
    assert_eq!(
        empty_xdg,
        PathBuf::from("/home/user/.config/hue-lights/config.json")
    );
    assert!(config_path_from("hue-lights", None, None).is_err());
    assert!(config_path_from("hue-lights", Some(Path::new("")), Some(Path::new(""))).is_err());
    assert!(config_path_from("hue-lights", None, Some(Path::new(""))).is_err());
    assert!(config_path_from("", Some(Path::new("/tmp/xdg")), None).is_err());
}

#[test]
fn explicit_config_override_wins_without_environment_paths() {
    let override_path = config_path_with_override_from(
        "hue-lights",
        Some(Path::new("/tmp/override.json")),
        None,
        None,
    )
    .expect("override path");
    assert_eq!(override_path, PathBuf::from("/tmp/override.json"));
    let fallback = config_path_with_override_from(
        "hue-lights",
        None,
        Some(Path::new("/tmp/xdg")),
        None,
    )
    .expect("fallback path");
    assert_eq!(fallback, PathBuf::from("/tmp/xdg/hue-lights/config.json"));
    assert!(config_path_with_override_from(
        "hue-lights",
        Some(Path::new("")),
        Some(Path::new("/tmp/xdg")),
        None
    )
    .is_err());
    assert!(config_path_with_override_from("hue-lights", None, None, None).is_err());
}

#[test]
fn write_atomic_creates_parents_writes_full_config_and_sets_0600() {
    let temp = TempDir::new("write-atomic");
    let config_path = temp
        .path()
        .join("nested")
        .join("hue-lights")
        .join("config.json");
    let config = CommonConfig::with_required(
        "token-xyz".to_owned(),
        "http://localhost:3000/v1".to_owned(),
    )
    .validate()
    .expect("valid config");
    config_file_write(&config_path, &config);
    assert_eq!(mode_of(&config_path), 0o600);
    let reloaded: CommonConfig =
        framework::config_file::load_from_path(&config_path).expect("reload");
    assert_eq!(reloaded, config);
    let contents = fs::read_to_string(&config_path).expect("read written config");
    assert!(contents.ends_with('\n'));
    let value: serde_json::Value = serde_json::from_str(&contents).expect("valid written json");
    let object = value.as_object().expect("object");
    assert_eq!(object.len(), 14);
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
        "textColor",
        "thinkingTextColor",
        "toolCallColor",
        "agentResponseColor",
        "notificationColor",
    ] {
        assert!(object.contains_key(key), "missing key {key}");
    }
    assert_eq!(object["textColor"], DEFAULT_TEXT_COLOR);
    assert_eq!(object["thinkingTextColor"], DEFAULT_THINKING_TEXT_COLOR);
    assert_eq!(object["toolCallColor"], DEFAULT_TOOL_CALL_COLOR);
    assert_eq!(object["agentResponseColor"], DEFAULT_AGENT_RESPONSE_COLOR);
    assert_eq!(object["notificationColor"], DEFAULT_NOTIFICATION_COLOR);
    let parent_entries: Vec<String> = fs::read_dir(config_path.parent().expect("parent"))
        .expect("read parent")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(parent_entries, vec!["config.json".to_owned()]);
}

fn config_file_write(path: &Path, config: &CommonConfig) {
    framework::config_file::write_config_atomic(path, config).expect("write config");
}

#[test]
fn write_atomic_rename_failure_cleans_up_temp_file() {
    let temp = TempDir::new("rename-failure");
    let target = temp.path().join("config.json");
    fs::create_dir(&target).expect("create target directory");
    let error = write_atomic(&target, b"{}").expect_err("rename onto directory fails");
    assert!(error.message().contains("replace config"));
    let entries: Vec<String> = fs::read_dir(temp.path())
        .expect("read temp dir")
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["config.json".to_owned()]);
}

#[test]
fn bootstrap_prompts_for_optional_token_and_base_url_writes_0600_file() {
    let temp = TempDir::new("bootstrap-empty-token");
    let config_path = temp
        .path()
        .join("nested")
        .join("hue-lights")
        .join("config.json");
    let mut prompt = Vec::new();
    let inputs = ["".to_owned(), "http://localhost:3000/v1".to_owned()];
    let mut cursor = 0usize;
    let mut secret_flags = Vec::new();
    let config = load_or_bootstrap_with::<CommonConfig, _, _>(
        &config_path,
        &mut prompt,
        |secret| {
            secret_flags.push(secret);
            let value = inputs[cursor].clone();
            cursor += 1;
            Ok(value)
        },
    )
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
    let reloaded: CommonConfig =
        framework::config_file::load_from_path(&config_path).expect("reload");
    assert_eq!(reloaded, config);
}

#[test]
fn bootstrap_with_token_writes_config() {
    let temp = TempDir::new("bootstrap-token");
    let config_path = temp.path().join("config.json");
    let mut prompt = Vec::new();
    let inputs = ["token-123".to_owned(), "https://example.com/v1".to_owned()];
    let mut cursor = 0usize;
    let config = load_or_bootstrap_with::<CommonConfig, _, _>(
        &config_path,
        &mut prompt,
        |_| {
            let value = inputs[cursor].clone();
            cursor += 1;
            Ok(value)
        },
    )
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
    let config = load_or_bootstrap_with::<CommonConfig, _, _>(&config_path, &mut prompt, |_| {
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
fn non_tty_missing_config_fails_without_prompting_or_writing() {
    let temp = TempDir::new("non-tty-missing");
    let config_path = temp.path().join("config.json");
    let mut prompt = Vec::new();
    let error = load_or_bootstrap_tty_with::<CommonConfig, _, _>(
        &config_path,
        &mut prompt,
        |_| panic!("must not prompt on non-TTY missing config"),
        false,
    )
    .expect_err("non-tty missing config rejected");
    assert!(error.message().contains("does not exist"));
    assert!(error.message().contains("not a terminal"));
    assert!(prompt.is_empty());
    assert!(!config_path.exists());
}

#[test]
fn non_tty_existing_config_loads_without_prompting() {
    let temp = TempDir::new("non-tty-existing");
    let config_path = temp.path().join("config.json");
    fs::write(&config_path, minimal_json()).expect("write config");
    let mut prompt = Vec::new();
    let config = load_or_bootstrap_tty_with::<CommonConfig, _, _>(
        &config_path,
        &mut prompt,
        |_| panic!("must not prompt when config exists"),
        false,
    )
    .expect("load existing");
    assert_eq!(config.base_url, "https://example.com/v1");
    assert!(prompt.is_empty());
}

#[test]
fn tty_bootstrap_missing_config_prompts_and_writes() {
    let temp = TempDir::new("tty-bootstrap");
    let config_path = temp.path().join("config.json");
    let mut prompt = Vec::new();
    let inputs = ["".to_owned(), "https://example.com/v1".to_owned()];
    let mut cursor = 0usize;
    let config = load_or_bootstrap_tty_with::<CommonConfig, _, _>(
        &config_path,
        &mut prompt,
        |_| {
            let value = inputs[cursor].clone();
            cursor += 1;
            Ok(value)
        },
        true,
    )
    .expect("tty bootstrap succeeds");
    assert_eq!(config.base_url, "https://example.com/v1");
    assert_eq!(mode_of(&config_path), 0o600);
}

#[test]
fn malformed_existing_config_fails_without_reprompt_or_overwrite() {
    let temp = TempDir::new("malformed");
    let config_path = temp.path().join("config.json");
    fs::write(&config_path, b"{not json").expect("write malformed config");
    let mut prompt = Vec::new();
    let error = load_or_bootstrap_with::<CommonConfig, _, _>(&config_path, &mut prompt, |_| {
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
    let result: Result<CommonConfig, ConfigError> =
        load_or_bootstrap_with::<CommonConfig, _, _>(&config_path, &mut prompt, |_| {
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
    let result: Result<CommonConfig, ConfigError> =
        load_or_bootstrap_with::<CommonConfig, _, _>(&bad_token_path, &mut prompt, |_| {
            let value = lines[index].clone();
            index += 1;
            Ok(value)
        });
    assert!(result.is_err());
    assert!(!bad_token_path.exists());
}

#[test]
fn bootstrap_read_error_does_not_prompt_or_write() {
    let temp = TempDir::new("read-error");
    let directory_path = temp.path().join("config-dir");
    fs::create_dir_all(&directory_path).expect("create directory");
    let mut prompt = Vec::new();
    let error = load_or_bootstrap_with::<CommonConfig, _, _>(
        &directory_path,
        &mut prompt,
        |_| panic!("must not prompt on read error"),
    )
    .expect_err("directory read error");
    assert!(error.message().contains("read config"));
    assert!(prompt.is_empty());
    assert!(directory_path.is_dir());
}

#[test]
fn debug_output_redacts_token() {
    let config = CommonConfig::parse_json(
        r##"{
            "apiToken": "super-secret-token",
            "baseUrl": "https://example.com/v1",
            "textColor": "#010203",
            "thinkingTextColor": "#040506",
            "toolCallColor": "#070809",
            "agentResponseColor": "#0a0b0c",
            "notificationColor": "#0d0e0f"
        }"##,
    )
    .expect("valid config");
    let debug = format!("{config:?}");
    assert!(!debug.contains("super-secret-token"));
    assert!(debug.contains("<redacted>"));
    assert!(debug.contains("text_color: \"#010203\""));
    assert!(debug.contains("thinking_text_color: \"#040506\""));
    assert!(debug.contains("tool_call_color: \"#070809\""));
    assert!(debug.contains("agent_response_color: \"#0a0b0c\""));
    assert!(debug.contains("notification_color: \"#0d0e0f\""));
}
