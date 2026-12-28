use std::sync::Arc;

use framework::{
    AgentError, AssistantMessage, ChatMessage, ContextBudget, ContextError, ContextManager,
    ContextPruning, ConversationHistory, DEFAULT_MAX_TOOL_OUTPUT_BYTES,
    DEFAULT_SAFETY_MARGIN_TOKENS, PromptError, PromptInput, PromptTokenCounter,
    TOOL_OUTPUT_ELISION_MARKER, TemplateOptions, ToolCall, ToolDefinition, Turn,
    cap_tool_output, deepseek_exact_prompt_counter, minicpm_exact_prompt_counter,
};

#[derive(Default)]
struct FakePromptCounter {
    fail: bool,
}

impl PromptTokenCounter for FakePromptCounter {
    fn count_prompt_tokens(&self, input: &PromptInput) -> Result<usize, PromptError> {
        if self.fail {
            return Err(PromptError::MissingMessages);
        }
        let mut tokens = 0usize;
        if let Some(system_prompt) = &input.system_prompt {
            tokens += 10 + system_prompt.len();
        }
        for tool in &input.tools {
            tokens += 5 + tool.name.len() + tool.description.len();
        }
        for message in &input.messages {
            tokens += match message {
                ChatMessage::System { content } => 1 + content.len(),
                ChatMessage::User { content } => 2 + content.len(),
                ChatMessage::SyntheticEvent { event } => 2 + event.text().len(),
                ChatMessage::Assistant {
                    content,
                    reasoning_content,
                    tool_calls,
                } => {
                    let content_len = content.as_deref().map_or(0, str::len);
                    let reasoning_len = reasoning_content.as_deref().map_or(0, str::len);
                    let calls: usize = tool_calls
                        .iter()
                        .map(|call| {
                            3 + call.id.len()
                                + call.function.name.len()
                                + call.function.arguments.len()
                        })
                        .sum();
                    4 + content_len + reasoning_len + calls
                }
                ChatMessage::Tool {
                    tool_call_id,
                    content,
                } => 6 + tool_call_id.len() + content.len(),
            };
        }
        Ok(tokens)
    }
}

fn assistant(content: &str) -> AssistantMessage {
    AssistantMessage {
        content: content.to_owned(),
        reasoning_content: None,
        tool_calls: Vec::new(),
    }
}

fn assistant_calling(content: &str, calls: Vec<ToolCall>) -> AssistantMessage {
    AssistantMessage {
        content: content.to_owned(),
        reasoning_content: None,
        tool_calls: calls,
    }
}

fn plain_history(turn_count: usize) -> ConversationHistory {
    let mut history = ConversationHistory::new();
    for index in 0..turn_count {
        history
            .append_user(format!("t{}", index + 1))
            .expect("append user");
        history
            .append_assistant(&assistant(&format!("a{}", index + 1)))
            .expect("append assistant");
    }
    history
}

fn fake_counter() -> Arc<dyn PromptTokenCounter> {
    Arc::new(FakePromptCounter::default())
}

fn manager_with_available(
    available_prompt_tokens: usize,
    prompt_counter: Arc<dyn PromptTokenCounter>,
) -> ContextManager {
    let budget = ContextBudget::new(available_prompt_tokens + 1, 1)
        .with_safety_margin_tokens(0)
        .with_max_tool_output_bytes(1024);
    ContextManager::new(budget, prompt_counter).expect("valid context manager")
}

fn sample_tool() -> ToolDefinition {
    ToolDefinition::new("read", "read file", framework::empty_parameters())
}

fn prompt_input(
    messages: Vec<ChatMessage>,
    system_prompt: Option<&str>,
    tools: &[ToolDefinition],
    template: &TemplateOptions,
) -> PromptInput {
    PromptInput {
        system_prompt: system_prompt.map(str::to_owned),
        messages,
        tools: tools.to_vec(),
        template: template.clone(),
    }
}

fn invalid_budget(result: Result<(), ContextError>) -> (&'static str, String) {
    match result {
        Err(ContextError::InvalidBudget { field, message }) => (field, message),
        other => panic!("expected invalid budget error, got {other:?}"),
    }
}

#[test]
fn budget_defaults_and_available_prompt_tokens_validate() {
    assert_eq!(DEFAULT_SAFETY_MARGIN_TOKENS, 64);
    assert_eq!(DEFAULT_MAX_TOOL_OUTPUT_BYTES, 16 * 1024);

    let budget = ContextBudget::new(1000, 100);
    assert_eq!(budget.context_window_tokens, 1000);
    assert_eq!(budget.reserved_output_tokens, 100);
    assert_eq!(budget.safety_margin_tokens, 64);
    assert_eq!(budget.max_tool_output_bytes, 16384);
    assert_eq!(budget.validate(), Ok(()));
    assert_eq!(budget.available_prompt_tokens(), Ok(836));

    let zero_margin = budget
        .clone()
        .with_safety_margin_tokens(0)
        .with_max_tool_output_bytes(128);
    assert_eq!(zero_margin.safety_margin_tokens, 0);
    assert_eq!(zero_margin.max_tool_output_bytes, 128);
    assert_eq!(zero_margin.validate(), Ok(()));
    assert_eq!(zero_margin.available_prompt_tokens(), Ok(900));
}

#[test]
fn budget_rejects_invalid_fields() {
    assert_eq!(
        invalid_budget(ContextBudget::new(0, 1).validate()).0,
        "context_window_tokens"
    );
    assert_eq!(
        invalid_budget(ContextBudget::new(100, 0).validate()).0,
        "reserved_output_tokens"
    );
    assert_eq!(
        invalid_budget(
            ContextBudget::new(100, 1)
                .with_max_tool_output_bytes(0)
                .validate()
        )
        .0,
        "max_tool_output_bytes"
    );
    assert_eq!(
        invalid_budget(
            ContextBudget::new(100, 50)
                .with_safety_margin_tokens(50)
                .validate()
        )
        .0,
        "context_window_tokens"
    );
    assert_eq!(
        invalid_budget(
            ContextBudget::new(100, 60)
                .with_safety_margin_tokens(40)
                .validate()
        )
        .0,
        "context_window_tokens"
    );
    assert_eq!(
        invalid_budget(
            ContextBudget::new(usize::MAX, usize::MAX)
                .with_safety_margin_tokens(1)
                .validate()
        )
        .0,
        "safety_margin_tokens"
    );

    let manager_error = ContextManager::new(
        ContextBudget::new(0, 1),
        fake_counter(),
    )
    .expect_err("invalid budget should fail manager construction");
    assert!(matches!(
        manager_error,
        ContextError::InvalidBudget {
            field: "context_window_tokens",
            ..
        }
    ));

    let history_error = ConversationHistory::with_max_tool_output_bytes(0)
        .expect_err("zero tool output cap should fail");
    assert!(matches!(
        history_error,
        ContextError::InvalidBudget {
            field: "max_tool_output_bytes",
            ..
        }
    ));
}

#[test]
fn history_groups_turns_and_steps_with_safe_read_access() {
    let mut history = ConversationHistory::new();
    assert_eq!(history.max_tool_output_bytes(), DEFAULT_MAX_TOOL_OUTPUT_BYTES);
    assert!(history.is_empty());
    assert_eq!(history.turn_count(), 0);
    assert!(history.last_turn().is_none());

    history.append_user("read").expect("append user");
    let calls = vec![
        ToolCall::function("c1", "read_file", "{\"path\":\"a\"}"),
        ToolCall::function("c2", "read_file", "{\"path\":\"b\"}"),
    ];
    let calling = assistant_calling("calling", calls.clone());
    history
        .append_assistant(&calling)
        .expect("append assistant with calls");
    assert_eq!(
        history
            .append_tool_result("c2", "second")
            .expect("append second result"),
        "second"
    );
    assert_eq!(
        history
            .append_tool_result("c1", "first")
            .expect("append first result"),
        "first"
    );
    let final_message = assistant("done");
    history
        .append_assistant(&final_message)
        .expect("append final assistant");

    assert_eq!(history.turn_count(), 1);
    assert!(!history.is_empty());
    let turn = &history.turns()[0];
    assert_eq!(turn.user_content(), "read");
    assert_eq!(turn.user_message(), ChatMessage::user("read"));
    assert!(turn.is_complete());
    assert_eq!(turn.steps().len(), 2);

    let first_step = &turn.steps()[0];
    assert_eq!(first_step.assistant(), &calling);
    assert!(first_step.is_complete());
    let result_ids: Vec<&str> = first_step
        .tool_results()
        .iter()
        .map(|result| result.tool_call_id.as_str())
        .collect();
    assert_eq!(result_ids, vec!["c1", "c2"]);
    assert_eq!(first_step.tool_results()[0].content, "first");
    assert_eq!(first_step.tool_results()[1].content, "second");

    let second_step = &turn.steps()[1];
    assert_eq!(second_step.assistant(), &final_message);
    assert!(second_step.tool_results().is_empty());
    assert!(second_step.is_complete());

    let messages = history.messages();
    assert_eq!(
        messages,
        vec![
            ChatMessage::user("read"),
            ChatMessage::from_assistant(&calling),
            ChatMessage::tool("c1", "first"),
            ChatMessage::tool("c2", "second"),
            ChatMessage::from_assistant(&final_message),
        ]
    );
    assert_eq!(turn.messages(), messages);
    assert_eq!(history.last_turn(), Some(turn));
}

#[test]
fn history_rejects_invalid_appends_without_mutation() {
    let mut history = ConversationHistory::new();
    let before = history.clone();
    assert_eq!(
        history.append_assistant(&assistant("x")),
        Err(ContextError::EmptyHistory)
    );
    assert_eq!(history, before);

    let missing = "missing".to_owned();
    assert_eq!(
        history.append_tool_result("missing", "content"),
        Err(ContextError::UnmatchedToolResult {
            tool_call_id: missing
        })
    );
    assert_eq!(history, before);

    history.append_user("u").expect("append user");
    let before_step = history.clone();
    assert_eq!(
        history.append_tool_result("missing", "content"),
        Err(ContextError::UnmatchedToolResult {
            tool_call_id: "missing".to_owned()
        })
    );
    assert_eq!(history, before_step);

    let empty_id = assistant_calling("x", vec![ToolCall::function("", "read", "{}")]);
    assert_eq!(
        history.append_assistant(&empty_id),
        Err(ContextError::EmptyToolCallId { index: 0 })
    );
    assert_eq!(history, before_step);

    let duplicate = assistant_calling(
        "x",
        vec![
            ToolCall::function("dup", "read", "{}"),
            ToolCall::function("dup", "write", "{}"),
        ],
    );
    assert_eq!(
        history.append_assistant(&duplicate),
        Err(ContextError::DuplicateToolCallId {
            tool_call_id: "dup".to_owned()
        })
    );
    assert_eq!(history, before_step);

    history
        .append_assistant(&assistant_calling(
            "calling",
            vec![ToolCall::function("c1", "read", "{}")],
        ))
        .expect("append assistant with call");
    let before_pending = history.clone();
    assert_eq!(
        history.append_assistant(&assistant("next")),
        Err(ContextError::PendingToolResults {
            turn_index: 0,
            pending: 1,
        })
    );
    assert_eq!(history, before_pending);
    assert_eq!(
        history.append_user("next user"),
        Err(ContextError::PendingToolResults {
            turn_index: 0,
            pending: 1,
        })
    );
    assert_eq!(history, before_pending);
    assert_eq!(
        history.append_tool_result("unknown", "x"),
        Err(ContextError::UnmatchedToolResult {
            tool_call_id: "unknown".to_owned()
        })
    );
    assert_eq!(history, before_pending);

    history
        .append_tool_result("c1", "result")
        .expect("append matched result");
    assert_eq!(
        history.append_tool_result("c1", "duplicate"),
        Err(ContextError::DuplicateToolResult {
            tool_call_id: "c1".to_owned()
        })
    );
    history.append_assistant(&assistant("done")).expect("append final");
    let before_terminal = history.clone();
    assert_eq!(
        history.append_assistant(&assistant("again")),
        Err(ContextError::AssistantAfterTerminalStep { turn_index: 0 })
    );
    assert_eq!(history, before_terminal);

    history.append_user("second turn").expect("append next user");
    assert_eq!(history.turn_count(), 2);
    assert_eq!(
        history.last_turn().expect("last turn").user_content(),
        "second turn"
    );
}

#[test]
fn tool_output_caps_use_utf8_safe_head_tail_elision() {
    let marker = TOOL_OUTPUT_ELISION_MARKER;
    assert_eq!(cap_tool_output("short", 8), "short");

    let ascii = "0123456789".repeat(5);
    let capped_ascii = cap_tool_output(&ascii, 32);
    assert_eq!(
        capped_ascii,
        format!(
            "{}{}{}",
            &ascii[..6],
            marker,
            &ascii[ascii.len() - 7..]
        )
    );
    assert_eq!(capped_ascii.len(), 32);

    let utf8 = "😀".repeat(30);
    let capped_utf8 = cap_tool_output(&utf8, 32);
    assert!(capped_utf8.len() <= 32);
    assert!(capped_utf8.contains(marker));
    assert!(capped_utf8.starts_with('😀'));
    assert!(capped_utf8.ends_with('😀'));
    assert_eq!(capped_utf8, format!("😀{marker}😀"));

    let mixed = format!("a{}z", "é".repeat(40));
    for cap in [1, 5, 18, marker.len(), marker.len() + 1, 33, 64] {
        let capped = cap_tool_output(&mixed, cap);
        assert!(capped.len() <= cap, "cap {cap} produced {}", capped.len());
    }
    assert_eq!(
        cap_tool_output("longer than the marker", marker.len()),
        marker
    );
    let tiny = cap_tool_output("longer than the marker", 5);
    assert_eq!(tiny.len(), 5);
    assert_eq!(tiny, &marker[..5]);
    assert_eq!(cap_tool_output("longer than the marker", 0), "");

    let mut history = ConversationHistory::with_max_tool_output_bytes(32)
        .expect("construct capped history");
    assert_eq!(history.max_tool_output_bytes(), 32);
    history.append_user("read").expect("append user");
    history
        .append_assistant(&assistant_calling(
            "calling",
            vec![ToolCall::function("c1", "read", "{}")],
        ))
        .expect("append assistant");
    let stored = history
        .append_tool_result("c1", "😀".repeat(30))
        .expect("append capped result");
    assert!(stored.len() <= 32);
    assert!(stored.contains(marker));
    assert_eq!(
        history.turns()[0].steps()[0].tool_results()[0].content,
        stored
    );
}

#[test]
fn projection_selects_contiguous_newest_suffix_at_exact_boundaries() {
    let history = plain_history(3);
    let before = history.clone();
    let tools = vec![sample_tool()];
    let template = TemplateOptions {
        enable_thinking: Some(false),
        drop_thinking: Some(true),
        reasoning_effort: Some("high".to_owned()),
        add_generation_prompt: true,
    };

    let manager = manager_with_available(51, fake_counter());
    let projection = manager
        .project(&history, Some("sys"), &tools, &template)
        .expect("project suffix of two turns");
    assert_eq!(projection.prompt_tokens, 51);
    assert_eq!(projection.available_prompt_tokens, 51);
    assert_eq!(
        projection.pruning,
        ContextPruning {
            omitted_turns: 1,
            omitted_tokens: 10,
        }
    );
    assert_eq!(projection.input.system_prompt.as_deref(), Some("sys"));
    assert_eq!(projection.input.tools, tools);
    assert_eq!(projection.input.template, template);
    let expected_messages: Vec<ChatMessage> = history.turns()[1..]
        .iter()
        .flat_map(Turn::messages)
        .collect();
    assert_eq!(projection.input.messages, expected_messages);
    assert_eq!(history, before);

    let manager = manager_with_available(50, fake_counter());
    let projection = manager
        .project(&history, Some("sys"), &tools, &template)
        .expect("project suffix of one turn");
    assert_eq!(projection.prompt_tokens, 41);
    assert_eq!(
        projection.pruning,
        ContextPruning {
            omitted_turns: 2,
            omitted_tokens: 20,
        }
    );
    assert_eq!(
        projection.input.messages,
        history.turns()[2].messages()
    );

    let exact = manager_with_available(41, fake_counter());
    let projection = exact
        .project(&history, Some("sys"), &tools, &template)
        .expect("exact fit includes newest turn");
    assert_eq!(projection.prompt_tokens, 41);
    assert_eq!(projection.pruning.omitted_turns, 2);
    assert_eq!(history, before);

    let overflow = manager_with_available(40, fake_counter())
        .project(&history, Some("sys"), &tools, &template)
        .expect_err("newest turn alone cannot fit");
    assert_eq!(
        overflow,
        ContextError::MandatoryTurnOverflow {
            required_tokens: 41,
            available_tokens: 40,
        }
    );
    assert_eq!(history, before);
}

#[test]
fn projection_keeps_multistep_turns_atomic() {
    let mut history = ConversationHistory::new();
    history.append_user("old").expect("append old user");
    history
        .append_assistant(&assistant("old reply"))
        .expect("append old assistant");
    history.append_user("new").expect("append new user");
    history
        .append_assistant(&assistant_calling(
            "call",
            vec![
                ToolCall::function("c1", "read", "{}"),
                ToolCall::function("c2", "read", "{}"),
            ],
        ))
        .expect("append tool call assistant");
    history
        .append_tool_result("c1", "r1")
        .expect("append first result");
    history
        .append_tool_result("c2", "r2")
        .expect("append second result");
    history.append_assistant(&assistant("done")).expect("append final");
    let before = history.clone();

    let template = TemplateOptions::default();
    let projection = manager_with_available(80, fake_counter())
        .project(&history, None, &[], &template)
        .expect("project newest multistep turn");
    assert_eq!(projection.prompt_tokens, 63);
    assert_eq!(
        projection.pruning,
        ContextPruning {
            omitted_turns: 1,
            omitted_tokens: 18,
        }
    );
    assert_eq!(
        projection.input.messages,
        history.turns()[1].messages()
    );
    assert_eq!(projection.input.messages.len(), 5);
    assert_eq!(history, before);

    let overflow = manager_with_available(50, fake_counter())
        .project(&history, None, &[], &template)
        .expect_err("multistep newest turn must not be split");
    assert_eq!(
        overflow,
        ContextError::MandatoryTurnOverflow {
            required_tokens: 63,
            available_tokens: 50,
        }
    );
    assert_eq!(history, before);
}

#[test]
fn projection_retains_newest_user_system_prompt_and_tools() {
    let mut history = ConversationHistory::new();
    history.append_user("hello").expect("append user");
    let tools = vec![sample_tool()];
    let template = TemplateOptions::default();
    let projection = manager_with_available(1000, fake_counter())
        .project(&history, Some("instructions"), &tools, &template)
        .expect("project single user turn");
    assert_eq!(
        projection.input.messages,
        vec![ChatMessage::user("hello")]
    );
    assert_eq!(
        projection.input.system_prompt.as_deref(),
        Some("instructions")
    );
    assert_eq!(projection.input.tools, tools);
    assert_eq!(projection.input.template, template);
    assert_eq!(projection.pruning, ContextPruning::default());
    assert_eq!(projection.prompt_tokens, 22 + 18 + 7);
}

#[test]
fn projection_reports_empty_incomplete_and_prompt_errors_without_mutation() {
    let template = TemplateOptions::default();
    let empty = ConversationHistory::new();
    assert_eq!(
        manager_with_available(100, fake_counter())
            .project(&empty, None, &[], &template),
        Err(ContextError::EmptyHistory)
    );

    let mut incomplete = ConversationHistory::new();
    incomplete.append_user("u").expect("append user");
    incomplete
        .append_assistant(&assistant_calling(
            "calling",
            vec![ToolCall::function("c1", "read", "{}")],
        ))
        .expect("append assistant");
    let before = incomplete.clone();
    assert_eq!(
        manager_with_available(1000, fake_counter())
            .project(&incomplete, None, &[], &template),
        Err(ContextError::IncompleteTurn { turn_index: 0 })
    );
    assert_eq!(incomplete, before);

    let mut history = ConversationHistory::new();
    history.append_user("u").expect("append user");
    let failing = Arc::new(FakePromptCounter { fail: true });
    let error = manager_with_available(1000, failing)
        .project(&history, None, &[], &template)
        .expect_err("prompt counter failure propagates");
    assert_eq!(error, ContextError::Prompt(PromptError::MissingMessages));
    let agent_error = AgentError::from(error);
    match agent_error {
        AgentError::Context { message } => {
            assert!(message.contains("prompt accounting failed"));
        }
        other => panic!("expected context agent error, got {other:?}"),
    }
}

fn assert_builtin_exact_overflow(counter: Arc<dyn PromptTokenCounter>) {
    let history = plain_history(3);
    let before = history.clone();
    let template = TemplateOptions::default();
    let tools: Vec<ToolDefinition> = Vec::new();
    let system_prompt = Some("system");
    let full_input = prompt_input(
        history.messages(),
        system_prompt,
        &tools,
        &template,
    );
    let full_tokens = counter
        .count_prompt_tokens(&full_input)
        .expect("count full prompt");
    let suffix_two_messages: Vec<ChatMessage> = history.turns()[1..]
        .iter()
        .flat_map(Turn::messages)
        .collect();
    let suffix_two_input = prompt_input(
        suffix_two_messages.clone(),
        system_prompt,
        &tools,
        &template,
    );
    let suffix_two_tokens = counter
        .count_prompt_tokens(&suffix_two_input)
        .expect("count two-turn suffix");
    let suffix_one_messages = history.turns()[2].messages();
    let suffix_one_input = prompt_input(
        suffix_one_messages.clone(),
        system_prompt,
        &tools,
        &template,
    );
    let suffix_one_tokens = counter
        .count_prompt_tokens(&suffix_one_input)
        .expect("count one-turn suffix");
    assert!(suffix_one_tokens < suffix_two_tokens);
    assert!(suffix_two_tokens < full_tokens);

    let projection = manager_with_available(suffix_two_tokens, Arc::clone(&counter))
        .project(&history, system_prompt, &tools, &template)
        .expect("project exact two-turn suffix");
    assert_eq!(projection.prompt_tokens, suffix_two_tokens);
    assert_eq!(projection.input.messages, suffix_two_messages);
    assert_eq!(
        projection.pruning,
        ContextPruning {
            omitted_turns: 1,
            omitted_tokens: full_tokens - suffix_two_tokens,
        }
    );
    assert_eq!(history, before);

    let projection = manager_with_available(suffix_two_tokens - 1, Arc::clone(&counter))
        .project(&history, system_prompt, &tools, &template)
        .expect("project one-turn suffix below boundary");
    assert_eq!(projection.prompt_tokens, suffix_one_tokens);
    assert_eq!(projection.input.messages, suffix_one_messages);
    assert_eq!(projection.pruning.omitted_turns, 2);
    assert_eq!(
        projection.pruning.omitted_tokens,
        full_tokens - suffix_one_tokens
    );
    assert_eq!(history, before);

    let overflow = manager_with_available(suffix_one_tokens - 1, Arc::clone(&counter))
        .project(&history, system_prompt, &tools, &template)
        .expect_err("exact newest turn overflow");
    assert_eq!(
        overflow,
        ContextError::MandatoryTurnOverflow {
            required_tokens: suffix_one_tokens,
            available_tokens: suffix_one_tokens - 1,
        }
    );
    assert_eq!(history, before);
}

#[test]
fn builtin_prompt_counters_enforce_exact_overflow_boundaries() {
    assert_builtin_exact_overflow(Arc::new(
        deepseek_exact_prompt_counter().expect("deepseek counter"),
    ));
    assert_builtin_exact_overflow(Arc::new(
        minicpm_exact_prompt_counter().expect("minicpm counter"),
    ));
}

fn assert_builtin_capped_tool_projection(counter: Arc<dyn PromptTokenCounter>) {
    let mut history = ConversationHistory::with_max_tool_output_bytes(64)
        .expect("construct capped history");
    history.append_user("read file").expect("append user");
    history
        .append_assistant(&assistant_calling(
            "Checking.",
            vec![ToolCall::function(
                "call_1",
                "read_file",
                "{\"path\":\"x\"}",
            )],
        ))
        .expect("append assistant tool call");
    let stored = history
        .append_tool_result("call_1", "é".repeat(100))
        .expect("append capped tool result");
    assert!(stored.len() <= 64);
    assert!(stored.contains(TOOL_OUTPUT_ELISION_MARKER));
    history
        .append_assistant(&assistant("Done."))
        .expect("append final assistant");
    let before = history.clone();

    let tools = vec![ToolDefinition::new(
        "read_file",
        "Read a file.",
        serde_json::json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"],
        }),
    )];
    let template = TemplateOptions::default();
    let projection = manager_with_available(100_000, Arc::clone(&counter))
        .project(&history, Some("Be brief."), &tools, &template)
        .expect("project capped history");
    assert_eq!(projection.pruning, ContextPruning::default());
    assert_eq!(projection.input.messages, history.messages());
    let tool_messages: Vec<&ChatMessage> = projection
        .input
        .messages
        .iter()
        .filter(|message| matches!(message, ChatMessage::Tool { .. }))
        .collect();
    assert_eq!(tool_messages.len(), 1);
    match tool_messages[0] {
        ChatMessage::Tool { content, .. } => assert_eq!(content, &stored),
        other => panic!("expected tool message, got {other:?}"),
    }
    assert_eq!(history, before);
}

#[test]
fn builtin_prompt_counters_project_capped_tool_results_without_mutation() {
    assert_builtin_capped_tool_projection(Arc::new(
        deepseek_exact_prompt_counter().expect("deepseek counter"),
    ));
    assert_builtin_capped_tool_projection(Arc::new(
        minicpm_exact_prompt_counter().expect("minicpm counter"),
    ));
}

#[test]
fn initial_context_is_prepended_and_dropped_before_older_turns() {
    let history = plain_history(2);
    let before = history.clone();
    let tools = Vec::new();
    let template = TemplateOptions::default();
    let full_messages = history.messages();

    let projection = manager_with_available(1000, fake_counter())
        .project_with_initial_context(&history, Some("sys"), Some("ctx"), &tools, &template)
        .expect("full prompt with initial context");
    assert_eq!(projection.prompt_tokens, 38);
    assert_eq!(projection.pruning, ContextPruning::default());
    assert_eq!(projection.input.messages[0], ChatMessage::user("ctx"));
    assert_eq!(projection.input.messages[1..], full_messages[..]);

    let projection = manager_with_available(37, fake_counter())
        .project_with_initial_context(&history, Some("sys"), Some("ctx"), &tools, &template)
        .expect("initial context dropped before turns");
    assert_eq!(projection.prompt_tokens, 33);
    assert_eq!(
        projection.pruning,
        ContextPruning {
            omitted_turns: 0,
            omitted_tokens: 5,
        }
    );
    assert_eq!(projection.input.messages, full_messages);

    let projection = manager_with_available(32, fake_counter())
        .project_with_initial_context(&history, Some("sys"), Some("ctx"), &tools, &template)
        .expect("older turn dropped after initial context");
    assert_eq!(projection.prompt_tokens, 23);
    assert_eq!(
        projection.pruning,
        ContextPruning {
            omitted_turns: 1,
            omitted_tokens: 15,
        }
    );
    assert_eq!(projection.input.messages, history.turns()[1].messages());

    let overflow = manager_with_available(22, fake_counter())
        .project_with_initial_context(&history, Some("sys"), Some("ctx"), &tools, &template)
        .expect_err("newest turn without initial context overflows");
    assert_eq!(
        overflow,
        ContextError::MandatoryTurnOverflow {
            required_tokens: 23,
            available_tokens: 22,
        }
    );

    let projection = manager_with_available(33, fake_counter())
        .project_with_initial_context(&history, Some("sys"), Some(""), &tools, &template)
        .expect("empty initial context is ignored");
    assert_eq!(projection.prompt_tokens, 33);
    assert_eq!(projection.pruning, ContextPruning::default());
    assert_eq!(projection.input.messages, full_messages);
    assert_eq!(history, before);
}

#[test]
fn builtin_prompt_counters_count_initial_context() {
    let history = plain_history(1);
    let tools = Vec::new();
    let template = TemplateOptions::default();
    for counter in [
        Arc::new(deepseek_exact_prompt_counter().expect("deepseek counter"))
            as Arc<dyn PromptTokenCounter>,
        Arc::new(minicpm_exact_prompt_counter().expect("minicpm counter")),
    ] {
        let without = manager_with_available(1_000_000, Arc::clone(&counter))
            .project_with_initial_context(&history, Some("system"), None, &tools, &template)
            .expect("project without initial context");
        let with = manager_with_available(1_000_000, Arc::clone(&counter))
            .project_with_initial_context(
                &history,
                Some("system"),
                Some("startup snapshot"),
                &tools,
                &template,
            )
            .expect("project with initial context");
        assert!(with.prompt_tokens > without.prompt_tokens);
        assert_eq!(with.input.messages[0], ChatMessage::user("startup snapshot"));
        assert_eq!(with.input.messages[1..], history.messages()[..]);

        let exact = manager_with_available(with.prompt_tokens, Arc::clone(&counter))
            .project_with_initial_context(
                &history,
                Some("system"),
                Some("startup snapshot"),
                &tools,
                &template,
            )
            .expect("exact boundary includes initial context");
        assert_eq!(exact.prompt_tokens, with.prompt_tokens);
        assert_eq!(exact.pruning, ContextPruning::default());

        let pruned = manager_with_available(with.prompt_tokens - 1, Arc::clone(&counter))
            .project_with_initial_context(
                &history,
                Some("system"),
                Some("startup snapshot"),
                &tools,
                &template,
            )
            .expect("initial context dropped before turns");
        assert_eq!(pruned.prompt_tokens, without.prompt_tokens);
        assert_eq!(pruned.pruning.omitted_turns, 0);
        assert_eq!(
            pruned.pruning.omitted_tokens,
            with.prompt_tokens - without.prompt_tokens
        );
        assert_eq!(pruned.input.messages, history.messages());
    }
}

#[test]
fn validate_initial_context_enforces_prompt_budget() {
    let tools = Vec::new();
    let template = TemplateOptions::default();
    let manager = manager_with_available(5, fake_counter());
    assert_eq!(
        manager.validate_initial_context(None, None, &tools, &template),
        Ok(())
    );
    assert_eq!(
        manager.validate_initial_context(None, Some(""), &tools, &template),
        Ok(())
    );
    assert_eq!(
        manager.validate_initial_context(None, Some("ctx"), &tools, &template),
        Ok(())
    );
    assert_eq!(
        manager.validate_initial_context(None, Some("ctx!"), &tools, &template),
        Err(ContextError::InitialContextOverflow {
            required_tokens: 6,
            available_tokens: 5,
        })
    );
    assert_eq!(
        manager.validate_initial_context(Some("sys"), Some("ctx"), &tools, &template),
        Err(ContextError::InitialContextOverflow {
            required_tokens: 18,
            available_tokens: 5,
        })
    );
}

#[test]
fn malformed_model_tool_arguments_are_normalized_for_both_prompt_renderers() {
    let mut history = ConversationHistory::new();
    history.append_user("run tools").expect("append user");
    history
        .append_assistant(&assistant_calling(
            "Calling.",
            vec![
                ToolCall::function("valid", "read_file", "{\"path\":\"a\"}"),
                ToolCall::function("invalid", "read_file", "{not json"),
                ToolCall::function("array", "read_file", "[1,2]"),
                ToolCall::function("whitespace", "read_file", "   "),
                ToolCall::function("empty", "read_file", ""),
            ],
        ))
        .expect("append assistant");
    for id in ["valid", "invalid", "array", "whitespace", "empty"] {
        history
            .append_tool_result(id, "tool error")
            .expect("append tool result");
    }
    history
        .append_assistant(&assistant("Done."))
        .expect("append final assistant");

    let stored = &history.turns()[0].steps()[0].assistant().tool_calls;
    let arguments: Vec<&str> = stored
        .iter()
        .map(|call| call.function.arguments.as_str())
        .collect();
    assert_eq!(
        arguments,
        vec!["{\"path\":\"a\"}", "{}", "{}", "{}", ""]
    );

    let tools = Vec::new();
    let template = TemplateOptions::default();
    for counter in [
        Arc::new(deepseek_exact_prompt_counter().expect("deepseek counter"))
            as Arc<dyn PromptTokenCounter>,
        Arc::new(minicpm_exact_prompt_counter().expect("minicpm counter"))
            as Arc<dyn PromptTokenCounter>,
    ] {
        let projection = manager_with_available(100_000, counter)
            .project(&history, Some("system"), &tools, &template)
            .expect("project history with malformed model arguments");
        assert_eq!(projection.input.messages, history.messages());
        assert_eq!(projection.pruning, ContextPruning::default());
    }
}
