use framework::{
    AgentConfig, AgentError, DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_READ_TIMEOUT_MS, EndpointConfig,
    ModelOptions, TemplateOptions, ToolChoice,
};

fn config_message(result: Result<(), AgentError>) -> String {
    match result {
        Err(AgentError::Config { message }) => message,
        other => panic!("expected config error, got {other:?}"),
    }
}

fn valid_endpoint() -> EndpointConfig {
    EndpointConfig::new("https://example.test/v1", "secret-token")
}

#[test]
fn defaults_match_contract() {
    let endpoint = valid_endpoint();
    assert_eq!(endpoint.connect_timeout_ms, DEFAULT_CONNECT_TIMEOUT_MS);
    assert_eq!(endpoint.read_timeout_ms, DEFAULT_READ_TIMEOUT_MS);
    assert!(endpoint.extra_headers.is_empty());

    let model = ModelOptions::new("deepseek-v4.1-flash-fast");
    assert_eq!(model.temperature, None);
    assert_eq!(model.top_p, None);
    assert_eq!(model.max_tokens, None);
    assert_eq!(model.reasoning_effort, None);
    assert_eq!(model.tool_choice, ToolChoice::Auto);
    assert!(model.stream);

    let template = TemplateOptions::default();
    assert_eq!(template.enable_thinking, None);
    assert_eq!(template.drop_thinking, None);
    assert_eq!(template.reasoning_effort, None);
    assert!(template.add_generation_prompt);

    let config = AgentConfig::new(endpoint, model);
    assert_eq!(config.template, TemplateOptions::default());
    assert_eq!(config.system_prompt, "");
}

#[test]
fn valid_agent_config_validates() {
    let endpoint = valid_endpoint();
    let mut model = ModelOptions::new("deepseek-v4.1-flash-fast");
    model.temperature = Some(1.0);
    model.top_p = Some(0.95);
    model.max_tokens = Some(1024);
    model.reasoning_effort = Some("high".to_owned());
    model.tool_choice = ToolChoice::Function("read_file".to_owned());
    let mut config = AgentConfig::new(endpoint, model).with_system_prompt("system prompt");
    config.template.reasoning_effort = Some("high".to_owned());
    config.template.enable_thinking = Some(true);
    assert_eq!(config.system_prompt, "system prompt");
    assert!(config.validate().is_ok());
}

#[test]
fn endpoint_rejects_invalid_base_urls() {
    for base_url in [
        "",
        "example.test/v1",
        "ftp://example.test/v1",
        "https://",
        "https:///v1",
        "https://user:pass@example.test/v1",
        "https://example.test/v1 ",
        "https://example.test/\n",
    ] {
        let endpoint = EndpointConfig::new(base_url, "secret-token");
        let message = config_message(endpoint.validate());
        assert!(!message.contains("secret-token"));
    }
}

#[test]
fn endpoint_accepts_empty_token_and_rejects_invalid_tokens_and_zero_timeouts() {
    let mut endpoint = EndpointConfig::new("https://example.test/v1", "");
    assert!(endpoint.validate().is_ok());

    endpoint.api_token = "   ".to_owned();
    let message = config_message(endpoint.validate());
    assert!(message.contains("whitespace or control characters"));

    for api_token in ["secret token", "secret\r\nX-Injected: yes", "token\0byte"] {
        endpoint.api_token = api_token.to_owned();
        let message = config_message(endpoint.validate());
        assert!(!message.contains("secret"));
    }

    endpoint.api_token = "secret-token".to_owned();
    assert!(endpoint.validate().is_ok());

    endpoint.connect_timeout_ms = 0;
    config_message(endpoint.validate());

    endpoint.connect_timeout_ms = DEFAULT_CONNECT_TIMEOUT_MS;
    endpoint.read_timeout_ms = 0;
    config_message(endpoint.validate());
}

#[test]
fn endpoint_validates_extra_headers() {
    let mut endpoint = valid_endpoint();
    endpoint
        .extra_headers
        .push(("X-Trace".to_owned(), "value".to_owned()));
    assert!(endpoint.validate().is_ok());

    for (name, value) in [
        ("", "value"),
        ("Bad Name", "value"),
        ("Bad:Name", "value"),
        ("X-Test", "line1\r\nX-Injected: yes"),
        ("X-Test", "line1\nline2"),
        ("X-Test", "nul\0byte"),
    ] {
        let mut endpoint = valid_endpoint();
        endpoint
            .extra_headers
            .push((name.to_owned(), value.to_owned()));
        config_message(endpoint.validate());
    }
}

#[test]
fn endpoint_debug_redacts_secrets() {
    let mut endpoint = EndpointConfig::new("https://user:pass@example.test/v1", "super-secret-token");
    endpoint
        .extra_headers
        .push(("X-Api-Key".to_owned(), "header-secret".to_owned()));
    let rendered = format!("{endpoint:?}");
    assert!(!rendered.contains("super-secret-token"));
    assert!(!rendered.contains("header-secret"));
    assert!(!rendered.contains("user:pass"));
    assert!(rendered.contains("X-Api-Key"));
    assert!(rendered.contains("<redacted>"));

    let config = AgentConfig::new(endpoint, ModelOptions::new("model"));
    let rendered = format!("{config:?}");
    assert!(!rendered.contains("super-secret-token"));
    assert!(!rendered.contains("header-secret"));
    assert!(!rendered.contains("user:pass"));
}

#[test]
fn model_options_validate_boundaries() {
    assert!(ModelOptions::new("model").validate().is_ok());

    for model in ["", "   ", " model", "model "] {
        config_message(ModelOptions::new(model).validate());
    }

    let mut options = ModelOptions::new("model");
    options.stream = false;
    config_message(options.validate());

    options = ModelOptions::new("model");
    options.temperature = Some(0.0);
    assert!(options.validate().is_ok());
    options.temperature = Some(2.0);
    assert!(options.validate().is_ok());
    options.temperature = Some(-0.1);
    config_message(options.validate());
    options.temperature = Some(f64::NAN);
    config_message(options.validate());
    options.temperature = Some(f64::INFINITY);
    config_message(options.validate());

    options = ModelOptions::new("model");
    options.top_p = Some(0.0);
    assert!(options.validate().is_ok());
    options.top_p = Some(1.0);
    assert!(options.validate().is_ok());
    options.top_p = Some(1.1);
    config_message(options.validate());
    options.top_p = Some(-0.1);
    config_message(options.validate());
    options.top_p = Some(f64::NAN);
    config_message(options.validate());

    options = ModelOptions::new("model");
    options.max_tokens = Some(1);
    assert!(options.validate().is_ok());
    options.max_tokens = Some(0);
    config_message(options.validate());

    options = ModelOptions::new("model");
    options.reasoning_effort = Some("low".to_owned());
    assert!(options.validate().is_ok());
    options.reasoning_effort = Some(" ".to_owned());
    config_message(options.validate());

    options = ModelOptions::new("model");
    options.tool_choice = ToolChoice::Function("read_file".to_owned());
    assert!(options.validate().is_ok());
    options.tool_choice = ToolChoice::Function(" ".to_owned());
    config_message(options.validate());
}

#[test]
fn template_options_validate_required_generation_prompt() {
    let mut template = TemplateOptions::default();
    assert!(template.validate().is_ok());

    template.enable_thinking = Some(false);
    template.drop_thinking = Some(true);
    template.reasoning_effort = Some("medium".to_owned());
    assert!(template.validate().is_ok());

    template.reasoning_effort = Some(" ".to_owned());
    config_message(template.validate());

    template.reasoning_effort = None;
    template.add_generation_prompt = false;
    config_message(template.validate());
}

#[test]
fn agent_config_requires_matching_reasoning_effort() {
    let mut config = AgentConfig::new(valid_endpoint(), ModelOptions::new("model"));
    config.model.reasoning_effort = Some("low".to_owned());
    config.template.reasoning_effort = Some("high".to_owned());
    let message = config_message(config.validate());
    assert!(message.contains("reasoning_effort"));

    config.template.reasoning_effort = Some("low".to_owned());
    assert!(config.validate().is_ok());
}
