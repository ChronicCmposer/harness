use framework::{
    AssistantMessage, ChatMessage, FunctionCall, SyntheticEvent, ToolCall, ToolChoice,
    ToolDefinition, ToolResult, TurnMetadata, TurnOutcome, UsageMetadata,
};
use serde_json::{Value, json};

#[test]
fn chat_messages_serialize_to_openai_shapes() {
    assert_eq!(
        ChatMessage::system("be brief").to_wire_json(),
        json!({"role": "system", "content": "be brief"})
    );
    assert_eq!(
        ChatMessage::user("hello").to_wire_json(),
        json!({"role": "user", "content": "hello"})
    );
    assert_eq!(
        ChatMessage::tool("call_1", "result").to_wire_json(),
        json!({"role": "tool", "tool_call_id": "call_1", "content": "result"})
    );
}

#[test]
fn assistant_message_includes_reasoning_and_tool_calls() {
    let call = ToolCall::function("call_1", "read_file", "{\"path\":\"a.rs\"}");
    let message = ChatMessage::assistant(
        "checking",
        Some("thinking".to_owned()),
        vec![call.clone()],
    );

    assert_eq!(
        message.to_wire_json(),
        json!({
            "role": "assistant",
            "content": "checking",
            "reasoning_content": "thinking",
            "tool_calls": [
                {
                    "id": "call_1",
                    "type": "function",
                    "function": {
                        "name": "read_file",
                        "arguments": "{\"path\":\"a.rs\"}"
                    }
                }
            ]
        })
    );

    let assistant = AssistantMessage {
        content: "checking".to_owned(),
        reasoning_content: Some("thinking".to_owned()),
        tool_calls: vec![call.clone()],
    };
    assert_eq!(ChatMessage::from_assistant(&assistant), message);
}

#[test]
fn assistant_message_omits_absent_optional_fields() {
    let message = ChatMessage::Assistant {
        content: None,
        reasoning_content: None,
        tool_calls: Vec::new(),
    };
    let wire = message.to_wire_json();
    assert_eq!(wire, json!({"role": "assistant", "content": ""}));
    let object = wire.as_object().expect("assistant wire is an object");
    assert!(!object.contains_key("reasoning_content"));
    assert!(!object.contains_key("tool_calls"));
}

#[test]
fn tool_calls_and_definitions_serialize_deterministically() {
    let call = ToolCall::function("call_1", "read_file", "{}");
    assert_eq!(call.kind, "function");
    assert_eq!(
        call.function.to_wire_json(),
        json!({"name": "read_file", "arguments": "{}"})
    );
    assert_eq!(
        call.to_wire_json(),
        json!({
            "id": "call_1",
            "type": "function",
            "function": {"name": "read_file", "arguments": "{}"}
        })
    );

    let definition = ToolDefinition::new(
        "current_time",
        "returns the current time",
        json!({"type": "object", "properties": {}}),
    );
    assert_eq!(
        definition.to_wire_json(),
        json!({
            "type": "function",
            "function": {
                "name": "current_time",
                "description": "returns the current time",
                "parameters": {"type": "object", "properties": {}}
            }
        })
    );

    let kindless = ToolCall {
        id: "call_2".to_owned(),
        kind: String::new(),
        function: FunctionCall::new("ping", "{}"),
    };
    assert_eq!(
        kindless.to_wire_json()["type"],
        Value::String("function".to_owned())
    );
}

#[test]
fn tool_choice_serializes_all_variants() {
    assert_eq!(ToolChoice::default(), ToolChoice::Auto);
    assert_eq!(ToolChoice::Auto.to_wire_json(), json!("auto"));
    assert_eq!(ToolChoice::None.to_wire_json(), json!("none"));
    assert_eq!(ToolChoice::Required.to_wire_json(), json!("required"));
    assert_eq!(
        ToolChoice::Function("read_file".to_owned()).to_wire_json(),
        json!({"type": "function", "function": {"name": "read_file"}})
    );
}

#[test]
fn wire_json_round_trips_deterministically() {
    let messages = [
        ChatMessage::system("system"),
        ChatMessage::user("user"),
        ChatMessage::assistant(
            "assistant",
            Some("reason".to_owned()),
            vec![ToolCall::function("call_1", "tool", "{\"a\":1}")],
        ),
        ChatMessage::tool("call_1", "tool output"),
    ];
    for message in messages {
        let encoded = serde_json::to_string(&message.to_wire_json()).expect("encode wire JSON");
        let decoded: Value = serde_json::from_str(&encoded).expect("decode wire JSON");
        assert_eq!(decoded, message.to_wire_json());
        assert_eq!(
            serde_json::to_string(&decoded).expect("re-encode wire JSON"),
            encoded
        );
    }
}

#[test]
fn tool_results_carry_error_state() {
    let success = ToolResult::success("ok");
    assert_eq!(success.content, "ok");
    assert!(!success.is_error);

    let failure = ToolResult::error("denied");
    assert_eq!(failure.content, "denied");
    assert!(failure.is_error);
}

#[test]
fn usage_and_turn_outcomes_aggregate_defaults() {
    let usage = UsageMetadata {
        prompt_tokens: 10,
        completion_tokens: 4,
        total_tokens: 14,
        cached_tokens: 2,
        cache_write_tokens: 1,
        reasoning_tokens: 3,
        cost: Some(0.25),
    };
    let metadata = TurnMetadata {
        finish_reason: Some("stop".to_owned()),
        usage: usage.clone(),
        ..TurnMetadata::default()
    };
    let outcome = TurnOutcome {
        message: AssistantMessage::default(),
        metadata: metadata.clone(),
    };

    assert_eq!(outcome.metadata, metadata);
    assert_eq!(outcome.metadata.usage, usage);
    assert_eq!(outcome.message.content, "");
    assert!(outcome.message.reasoning_content.is_none());
    assert!(outcome.message.tool_calls.is_empty());
}

#[test]
fn synthetic_event_frame_json_is_compact_round_trippable_and_escaped() {
    let event = SyntheticEvent::new(
        "evt-1",
        "scheduler",
        "job \"done\"",
        "line one\nline two",
        json!({"completed_at": "2026-12-29T06:58:54Z", "nested": {"ok": true}}),
    )
    .expect("event");

    let frame = event.frame_json();
    assert_eq!(
        frame,
        "{\"id\":\"evt-1\",\"source\":\"scheduler\",\"kind\":\"job \\\"done\\\"\",\"text\":\"line one\\nline two\",\"metadata\":{\"completed_at\":\"2026-12-29T06:58:54Z\",\"nested\":{\"ok\":true}}}"
    );
    assert!(!frame.contains('\n'));
    assert_eq!(SyntheticEvent::parse_frame_json(&frame), Ok(event));
}
