use framework::{
    ChatMessage, FunctionCall, MINICPM_CHAT_TEMPLATE_SHA256, MiniCpmRenderer, MiniCpmTemplateOptions,
    ModelFamily, PromptError, PromptInput, PromptRenderer, PromptTokenCounter, TemplateOptions,
    ToolCall, ToolDefinition, exact_prompt_counter_for_family, exact_prompt_counter_for_model,
    minicpm_exact_prompt_counter, minicpm_prompt_renderer, prompt_renderer_for_family,
    prompt_renderer_for_model, verify_minicpm_template,
};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/minicpm_prompt_fixtures.json"))
        .expect("parse minicpm prompt fixture")
}

fn parse_optional_string(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(other) => panic!("expected string or null, got {other:?}"),
    }
}

fn parse_optional_bool(value: Option<&Value>) -> Option<bool> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(other) => panic!("expected bool or null, got {other:?}"),
    }
}

fn parse_tool_call(value: &Value) -> ToolCall {
    let object = value.as_object().expect("tool call object");
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let kind = object
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("function")
        .to_owned();
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .expect("tool call name");
    let arguments = object
        .get("arguments")
        .and_then(Value::as_str)
        .expect("tool call arguments");
    ToolCall {
        id,
        kind,
        function: FunctionCall::new(name, arguments),
    }
}

fn parse_message(value: &Value) -> ChatMessage {
    let object = value.as_object().expect("message object");
    let role = object
        .get("role")
        .and_then(Value::as_str)
        .expect("message role");
    match role {
        "system" => ChatMessage::system(
            object
                .get("content")
                .and_then(Value::as_str)
                .expect("system content"),
        ),
        "user" => ChatMessage::user(
            object
                .get("content")
                .and_then(Value::as_str)
                .expect("user content"),
        ),
        "assistant" => {
            let content = match object.get("content") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.clone()),
                Some(other) => panic!("unexpected assistant content {other:?}"),
            };
            let reasoning_content = parse_optional_string(object.get("reasoning_content"));
            let tool_calls = object
                .get("tool_calls")
                .and_then(Value::as_array)
                .map(|calls| calls.iter().map(parse_tool_call).collect())
                .unwrap_or_default();
            ChatMessage::Assistant {
                content,
                reasoning_content,
                tool_calls,
            }
        }
        "tool" => ChatMessage::tool(
            object
                .get("tool_call_id")
                .and_then(Value::as_str)
                .unwrap_or(""),
            object
                .get("content")
                .and_then(Value::as_str)
                .expect("tool content"),
        ),
        other => panic!("unexpected role {other:?}"),
    }
}

fn parse_tool(value: &Value) -> ToolDefinition {
    let object = value.as_object().expect("tool object");
    ToolDefinition::new(
        object
            .get("name")
            .and_then(Value::as_str)
            .expect("tool name"),
        object
            .get("description")
            .and_then(Value::as_str)
            .expect("tool description"),
        object
            .get("parameters")
            .cloned()
            .expect("tool parameters"),
    )
}

fn parse_template(value: Option<&Value>) -> TemplateOptions {
    let Some(value) = value else {
        return TemplateOptions::default();
    };
    let object = value.as_object().expect("template options object");
    TemplateOptions {
        enable_thinking: parse_optional_bool(object.get("enable_thinking")),
        drop_thinking: parse_optional_bool(object.get("drop_thinking")),
        reasoning_effort: parse_optional_string(object.get("reasoning_effort")),
        add_generation_prompt: object
            .get("add_generation_prompt")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    }
}

fn parse_input(value: &Value) -> PromptInput {
    let object = value.as_object().expect("input object");
    let system_prompt = parse_optional_string(object.get("system_prompt"));
    let messages = object
        .get("messages")
        .and_then(Value::as_array)
        .expect("messages array")
        .iter()
        .map(parse_message)
        .collect();
    let tools = object
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| tools.iter().map(parse_tool).collect())
        .unwrap_or_default();
    PromptInput {
        system_prompt,
        messages,
        tools,
        template: parse_template(object.get("template")),
    }
}

fn error_kind(error: &PromptError) -> &'static str {
    match error {
        PromptError::UnsupportedOption { .. } => "unsupported_option",
        PromptError::UnsupportedRole { .. } => "unsupported_role",
        PromptError::UnsupportedMessage { .. } => "unsupported_message",
        PromptError::MissingMessages => "missing_messages",
        PromptError::UnsupportedModel { .. } => "unsupported_model",
        PromptError::TemplateAsset { .. } => "template_asset",
        PromptError::TemplateIntegrity { .. } => "template_integrity",
        PromptError::Tokenizer(_) => "tokenizer",
    }
}

#[test]
fn minicpm_prompt_fixtures_match_reference_exactly() {
    verify_minicpm_template().expect("pinned minicpm template hash matches");
    assert_eq!(
        MINICPM_CHAT_TEMPLATE_SHA256,
        "bc1f78ef8a86b6bdf64a056cf89dd0ac506db4f198ab363d85168e2500ab44dd"
    );
    let renderer = MiniCpmRenderer::new().expect("construct minicpm renderer");
    let counter = minicpm_exact_prompt_counter().expect("construct minicpm prompt counter");
    let fixture = fixture();
    let cases = fixture
        .get("cases")
        .and_then(Value::as_array)
        .expect("fixture cases");
    assert!(!cases.is_empty());
    for case in cases {
        let object = case.as_object().expect("case object");
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .expect("case name");
        let input = parse_input(object.get("input").expect("case input"));
        let expected_prompt = object
            .get("expected_prompt")
            .and_then(Value::as_str)
            .expect("expected prompt");
        let expected_tokens = object
            .get("expected_tokens")
            .and_then(Value::as_u64)
            .expect("expected tokens") as usize;
        let rendered = renderer
            .render(&input)
            .unwrap_or_else(|error| panic!("case {name} render failed: {error}"));
        assert_eq!(rendered, expected_prompt, "case {name} rendered prompt");
        let tokens = counter
            .count(&input)
            .unwrap_or_else(|error| panic!("case {name} count failed: {error}"));
        assert_eq!(tokens, expected_tokens, "case {name} token count");
        assert_eq!(
            counter
                .count_prompt_tokens(&input)
                .expect("trait prompt token count"),
            expected_tokens,
            "case {name} trait token count"
        );
    }
}

#[test]
fn minicpm_error_fixtures_fail_loudly() {
    let renderer = MiniCpmRenderer::new().expect("construct minicpm renderer");
    let fixture = fixture();
    let error_cases = fixture
        .get("error_cases")
        .and_then(Value::as_array)
        .expect("fixture error cases");
    assert!(!error_cases.is_empty());
    for case in error_cases {
        let object = case.as_object().expect("error case object");
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .expect("error case name");
        let input = parse_input(object.get("input").expect("error case input"));
        let expected_error = object
            .get("expected_error")
            .and_then(Value::as_str)
            .expect("expected error");
        let expected_contains = object
            .get("expected_error_contains")
            .and_then(Value::as_str)
            .expect("expected error contains");
        let error = renderer
            .render(&input)
            .expect_err(&format!("case {name} should fail"));
        assert_eq!(error_kind(&error), expected_error, "case {name} error kind");
        let message = error.to_string();
        assert!(
            message.contains(expected_contains),
            "case {name} error {message:?} should contain {expected_contains:?}"
        );
    }
}

#[test]
fn minicpm_template_options_defaults_and_validation() {
    let default_prompt = MiniCpmTemplateOptions::default();
    assert_eq!(default_prompt.enable_thinking, None);
    assert!(default_prompt.add_generation_prompt);
    let converted = MiniCpmTemplateOptions::from_template_options(&TemplateOptions::default())
        .expect("default template options convert");
    assert_eq!(converted, default_prompt);

    let mut drop_thinking = TemplateOptions::default();
    drop_thinking.drop_thinking = Some(false);
    let error = MiniCpmTemplateOptions::from_template_options(&drop_thinking)
        .expect_err("drop_thinking rejected");
    assert!(matches!(
        error,
        PromptError::UnsupportedOption {
            option: "drop_thinking",
            ..
        }
    ));

    let mut reasoning_effort = TemplateOptions::default();
    reasoning_effort.reasoning_effort = Some("high".to_owned());
    let error = MiniCpmTemplateOptions::from_template_options(&reasoning_effort)
        .expect_err("reasoning_effort rejected");
    assert!(matches!(
        error,
        PromptError::UnsupportedOption {
            option: "reasoning_effort",
            ..
        }
    ));

    let mut no_generation_prompt = TemplateOptions::default();
    no_generation_prompt.add_generation_prompt = false;
    let error = MiniCpmTemplateOptions::from_template_options(&no_generation_prompt)
        .expect_err("add_generation_prompt=false rejected");
    assert!(matches!(
        error,
        PromptError::UnsupportedOption {
            option: "add_generation_prompt",
            ..
        }
    ));
}

#[test]
fn minicpm_dispatch_and_counter_wiring() {
    assert!(prompt_renderer_for_family(ModelFamily::MiniCPM5_2B).is_ok());
    for model in [
        "MiniCPM5-2B",
        "openbmb/MiniCPM5-2B",
        "provider:minicpm-5-2b",
        "minicpm5",
    ] {
        assert!(
            prompt_renderer_for_model(model)
                .expect("renderer dispatch")
                .is_some(),
            "model {model}"
        );
        assert!(
            exact_prompt_counter_for_model(model)
                .expect("counter dispatch")
                .is_some(),
            "model {model}"
        );
    }
    assert!(prompt_renderer_for_model("unknown-model")
        .expect("unknown dispatch")
        .is_none());
    assert!(exact_prompt_counter_for_model("unknown-model")
        .expect("unknown dispatch")
        .is_none());

    let input = PromptInput::new(vec![ChatMessage::user("Dispatch check")]);
    let family_counter =
        exact_prompt_counter_for_family(ModelFamily::MiniCPM5_2B).expect("family counter");
    let direct_counter = minicpm_exact_prompt_counter().expect("direct counter");
    assert_eq!(
        family_counter
            .count_prompt_tokens(&input)
            .expect("family count"),
        direct_counter.count(&input).expect("direct count")
    );
    assert!(minicpm_prompt_renderer().is_ok());
}

