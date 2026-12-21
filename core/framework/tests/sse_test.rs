use framework::{AgentError, Observer, SseEvent, SseParser, StreamAssembler, TurnOutcome};
use serde_json::{Value, json};

#[derive(Default)]
struct RecordingObserver {
    events: Vec<String>,
}

impl Observer for RecordingObserver {
    fn on_text_delta(&mut self, delta: &str) {
        self.events.push(format!("text:{delta}"));
    }

    fn on_reasoning_delta(&mut self, delta: &str) {
        self.events.push(format!("reasoning:{delta}"));
    }
}

fn protocol_message<T: std::fmt::Debug>(result: Result<T, AgentError>) -> String {
    match result {
        Err(AgentError::Protocol { message }) => message,
        other => panic!("expected protocol error, got {other:?}"),
    }
}

fn sse_line(value: Value) -> String {
    format!("data: {value}\n\n")
}

fn tool_call_stream() -> String {
    [
        sse_line(json!({
            "id": "chatcmpl-tools",
            "choices": [{"index": 0, "delta": {
                "content": "ok",
                "tool_calls": [{
                    "index": 1,
                    "id": "call_b",
                    "type": "function",
                    "function": {"name": "current_time", "arguments": ""}
                }]
            }}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {"tool_calls": [{
                "index": 0,
                "id": "call_a",
                "type": "function",
                "function": {"name": "get_", "arguments": ""}
            }]}}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {
                "reasoning_content": "plan",
                "tool_calls": [{
                    "index": 0,
                    "function": {"name": "status", "arguments": "{\"x\":"}
                }]
            }}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {"tool_calls": [{
                "index": 0,
                "function": {"arguments": "1}"}
            }]}}]
        })),
        sse_line(json!({
            "choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat()
}

fn run_stream(raw: &str) -> (Result<TurnOutcome, AgentError>, RecordingObserver) {
    let mut assembler = StreamAssembler::new();
    let mut observer = RecordingObserver::default();
    let result = match assembler.feed_bytes(raw.as_bytes(), &mut observer) {
        Ok(()) => assembler.finish(),
        Err(error) => Err(error),
    };
    (result, observer)
}

#[test]
fn sse_parser_matches_across_every_chunk_split() {
    let raw = concat!(
        ": keepalive\r\n\r\n",
        "event: message\r\n",
        "data: {\"choices\":[{\"delta\":{\"content\":\"héllo\"}}]}\r\n\r\n",
        "data: first\r\n",
        "data: second\r\n\r\n",
        "data: [DONE]\r\n\r\n"
    )
    .as_bytes();
    let expected = vec![
        SseEvent::Data {
            event: Some("message".to_owned()),
            data: "{\"choices\":[{\"delta\":{\"content\":\"héllo\"}}]}".to_owned(),
        },
        SseEvent::Data {
            event: None,
            data: "first\nsecond".to_owned(),
        },
        SseEvent::Done,
    ];

    let collect = |chunks: &[&[u8]]| -> Result<(Vec<SseEvent>, bool), AgentError> {
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(parser.feed_bytes(chunk)?);
        }
        parser.finish()?;
        Ok((events, parser.done_seen()))
    };

    let whole = collect(&[raw]).expect("whole stream");
    assert_eq!(whole.0, expected);
    assert!(whole.1);

    let single_bytes: Vec<&[u8]> = raw.chunks(1).collect();
    let byte_by_byte = collect(&single_bytes).expect("byte-by-byte stream");
    assert_eq!(byte_by_byte.0, expected);

    for split in 0..=raw.len() {
        let (left, right) = raw.split_at(split);
        let parts: [&[u8]; 2] = [left, right];
        let split_result = collect(&parts).expect("split stream");
        assert_eq!(split_result.0, expected, "split at byte {split}");
    }
}

#[test]
fn sse_parser_handles_comments_empty_data_and_fields_without_space() {
    let mut parser = SseParser::new();
    let events = parser
        .feed_bytes(b": comment\n\ndata:\n\ndata:{\"x\":1}\n\nevent: message\ndata: {\"x\":2}\n\ndata: [DONE]\n\n")
        .expect("events");
    assert_eq!(
        events,
        vec![
            SseEvent::Data {
                event: None,
                data: "{\"x\":1}".to_owned(),
            },
            SseEvent::Data {
                event: Some("message".to_owned()),
                data: "{\"x\":2}".to_owned(),
            },
            SseEvent::Done,
        ]
    );
    assert!(parser.done_seen());
    parser.finish().expect("finished");
}

#[test]
fn sse_parser_rejects_malformed_framing_and_incomplete_streams() {
    let mut parser = SseParser::new();
    let message = protocol_message(parser.feed_bytes(b"data: \xff\n\n"));
    assert!(message.contains("invalid UTF-8"));
    assert!(message.contains("line 1"));

    let mut parser = SseParser::new();
    let events = parser
        .feed_bytes(b"data: {\"a\":1}\n\n")
        .expect("event");
    assert_eq!(events.len(), 1);
    let message = protocol_message(parser.finish());
    assert!(message.contains("[DONE]"));

    let mut parser = SseParser::new();
    assert!(
        parser
            .feed_bytes(b"data: {\"a\":1}")
            .expect("buffered")
            .is_empty()
    );
    let message = protocol_message(parser.finish());
    assert!(message.contains("truncated SSE line"));

    let mut parser = SseParser::new();
    assert!(
        parser
            .feed_bytes(b"data: {\"a\":1}\n")
            .expect("buffered")
            .is_empty()
    );
    let message = protocol_message(parser.finish());
    assert!(message.contains("truncated SSE event"));

    let mut parser = SseParser::new();
    let message = protocol_message(parser.feed_bytes(b"data: [DONE]\n\ndata: {\"a\":1}\n\n"));
    assert!(message.contains("after [DONE]"));

    let mut parser = SseParser::new();
    let message = protocol_message(parser.feed_bytes(b"data: [DONE]\n\ndata: [DONE]\n\n"));
    assert!(message.contains("duplicate [DONE]"));

    let mut parser = SseParser::new();
    parser
        .feed_bytes(b"data: [DONE]\n\n")
        .expect("done");
    parser.finish().expect("finish");
    let message = protocol_message(parser.feed_bytes(b""));
    assert!(message.contains("already finished"));
}

#[test]
fn assembler_assembles_content_reasoning_usage_and_metadata() {
    let usage = json!({
        "prompt_tokens": 100,
        "completion_tokens": 30,
        "total_tokens": 130,
        "prompt_tokens_details": {
            "cached_tokens": 40,
            "cache_write_tokens": 10,
            "other": 1
        },
        "completion_tokens_details": {"reasoning_tokens": 12},
        "cost": 0.0012,
        "unknown_extra": {"ignored": true}
    });
    let raw = [
        sse_line(json!({
            "id": "chatcmpl-1",
            "model": "deepseek-v4.1-flash-fast",
            "choices": [{"index": 0, "delta": {
                "role": "assistant",
                "reasoning_content": "think "
            }}]
        })),
        sse_line(json!({
            "id": "chatcmpl-1",
            "choices": [{"index": 0, "delta": {"content": "Hello"}}]
        })),
        sse_line(json!({
            "id": "chatcmpl-1",
            "choices": [{"index": 0, "delta": {"reasoning_content": "more"}}]
        })),
        sse_line(json!({
            "id": "chatcmpl-1",
            "choices": [{"index": 0, "delta": {"content": " world"}}]
        })),
        sse_line(json!({
            "id": "chatcmpl-1",
            "model": "deepseek-v4.1-flash-fast",
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
            "usage": usage
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();

    let (result, observer) = run_stream(&raw);
    let outcome = result.expect("outcome");
    assert_eq!(outcome.message.content, "Hello world");
    assert_eq!(outcome.message.reasoning_content.as_deref(), Some("think more"));
    assert!(outcome.message.tool_calls.is_empty());
    assert_eq!(observer.events, vec![
        "reasoning:think ".to_owned(),
        "text:Hello".to_owned(),
        "reasoning:more".to_owned(),
        "text: world".to_owned(),
    ]);
    let metadata = &outcome.metadata;
    assert_eq!(metadata.response_id.as_deref(), Some("chatcmpl-1"));
    assert_eq!(metadata.model.as_deref(), Some("deepseek-v4.1-flash-fast"));
    assert_eq!(metadata.finish_reason.as_deref(), Some("stop"));
    assert_eq!(metadata.http_status, None);
    assert_eq!(metadata.log_id, None);
    assert!(metadata.rate_limit_headers.is_empty());
    assert_eq!(metadata.retry_after, None);
    assert_eq!(metadata.retry_after_ms, None);
    let parsed = &metadata.usage;
    assert_eq!(parsed.prompt_tokens, 100);
    assert_eq!(parsed.completion_tokens, 30);
    assert_eq!(parsed.total_tokens, 130);
    assert_eq!(parsed.cached_tokens, 40);
    assert_eq!(parsed.cache_write_tokens, 10);
    assert_eq!(parsed.reasoning_tokens, 12);
    assert_eq!(parsed.cost, Some(0.0012));
}

#[test]
fn assembler_accepts_usage_only_events_and_fallback_usage_fields() {
    let raw = [
        sse_line(json!({
            "id": "usage-only",
            "choices": [],
            "usage": {
                "prompt_tokens": 5,
                "completion_tokens": 2,
                "total_tokens": 7,
                "prompt_cache_hit_tokens": 2,
                "cache_created_input_tokens": 1
            }
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();
    let (result, observer) = run_stream(&raw);
    let outcome = result.expect("outcome");
    assert_eq!(outcome.message.content, "");
    assert_eq!(outcome.message.reasoning_content, None);
    assert!(observer.events.is_empty());
    assert_eq!(outcome.metadata.response_id.as_deref(), Some("usage-only"));
    assert_eq!(outcome.metadata.usage.prompt_tokens, 5);
    assert_eq!(outcome.metadata.usage.completion_tokens, 2);
    assert_eq!(outcome.metadata.usage.total_tokens, 7);
    assert_eq!(outcome.metadata.usage.cached_tokens, 2);
    assert_eq!(outcome.metadata.usage.cache_write_tokens, 1);
    assert_eq!(outcome.metadata.usage.reasoning_tokens, 0);
    assert_eq!(outcome.metadata.usage.cost, None);

    let raw = [
        sse_line(json!({"usage": {"prompt_tokens": "9", "cached_tokens": 3}})),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();
    let (result, _) = run_stream(&raw);
    let outcome = result.expect("usage without choices");
    assert_eq!(outcome.metadata.usage.prompt_tokens, 9);
    assert_eq!(outcome.metadata.usage.cached_tokens, 3);
}

#[test]
fn assembler_preserves_multiple_interleaved_tool_calls() {
    let raw = tool_call_stream();
    let (result, observer) = run_stream(&raw);
    let outcome = result.expect("tool outcome");
    assert_eq!(outcome.message.content, "ok");
    assert_eq!(outcome.message.reasoning_content.as_deref(), Some("plan"));
    assert_eq!(outcome.metadata.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(observer.events, vec!["text:ok".to_owned(), "reasoning:plan".to_owned()]);
    assert_eq!(outcome.message.tool_calls.len(), 2);
    let first = &outcome.message.tool_calls[0];
    assert_eq!(first.id, "call_a");
    assert_eq!(first.kind, "function");
    assert_eq!(first.function.name, "get_status");
    assert_eq!(first.function.arguments, "{\"x\":1}");
    let second = &outcome.message.tool_calls[1];
    assert_eq!(second.id, "call_b");
    assert_eq!(second.kind, "function");
    assert_eq!(second.function.name, "current_time");
    assert_eq!(second.function.arguments, "");
}

#[test]
fn assembler_matches_across_byte_by_byte_delivery() {
    let raw = tool_call_stream();
    let (whole_result, whole_observer) = run_stream(&raw);
    let whole = whole_result.expect("whole");

    let mut assembler = StreamAssembler::new();
    let mut observer = RecordingObserver::default();
    for byte in raw.as_bytes() {
        assembler
            .feed_bytes(&[*byte], &mut observer)
            .expect("feed byte");
    }
    let byte_outcome = assembler.finish().expect("finish byte stream");
    assert_eq!(byte_outcome, whole);
    assert_eq!(observer.events, whole_observer.events);
}

#[test]
fn assembler_rejects_malformed_json_and_invalid_shapes() {
    let cases: Vec<(&str, &str)> = vec![
        ("{bad}", "invalid JSON in SSE event 1"),
        ("[]", "JSON must be an object"),
        ("{\"id\":1}", "field 'id' must be a string"),
        ("{\"usage\":[]}", "field 'usage' must be an object"),
        ("{\"choices\":{}}", "field 'choices' must be an array"),
        (
            "{\"choices\":[1]}",
            "choice must be an object",
        ),
        (
            "{\"choices\":[{\"delta\":[]}]}",
            "delta must be an object",
        ),
        (
            "{\"choices\":[{\"delta\":{\"content\":1}}]}",
            "field 'content' must be a string",
        ),
        (
            "{\"choices\":[{\"delta\":{\"reasoning_content\":1}}]}",
            "field 'reasoning_content' must be a string",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":{}}}]}",
            "delta.tool_calls must be an array",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[1]}}]}",
            "tool call delta must be an object",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[{\"id\":\"call_1\",\"function\":{\"name\":\"x\",\"arguments\":\"{}\"}}]}}]}",
            "tool call delta missing index",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":-1}]}}]}",
            "non-negative integer",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":[]}]}}]}",
            "tool call function must be an object",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":1}}]}}]}",
            "field 'name' must be a string",
        ),
    ];
    for (payload, expected) in cases {
        let raw = format!("data: {payload}\n\ndata: [DONE]\n\n");
        let (result, _) = run_stream(&raw);
        let message = protocol_message(result);
        assert!(message.contains(expected), "payload {payload}: {message}");
    }

    let raw = "data: [DONE]\n\ndata: {}\n\n";
    let (result, _) = run_stream(raw);
    let message = protocol_message(result);
    assert!(message.contains("after [DONE]"));
}

#[test]
fn assembler_rejects_missing_termination_and_truncated_streams() {
    let complete_event = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n";

    let (result, _) = run_stream(complete_event);
    let message = protocol_message(result);
    assert!(message.contains("without [DONE]"));

    let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}";
    let (result, _) = run_stream(raw);
    let message = protocol_message(result);
    assert!(message.contains("truncated SSE line"));

    let raw = "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n";
    let (result, _) = run_stream(raw);
    let message = protocol_message(result);
    assert!(message.contains("truncated SSE event"));
}

#[test]
fn assembler_rejects_incomplete_and_conflicting_tool_calls() {
    let cases: Vec<(&str, &str)> = vec![
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"name\":\"x\",\"arguments\":\"{}\"}}]}}]}",
            "missing an id",
        ),
        (
            "{\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\"}]}}]}",
            "missing a function name",
        ),
    ];
    for (payload, expected) in cases {
        let raw = format!(
            "data: {payload}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n"
        );
        let (result, _) = run_stream(&raw);
        let message = protocol_message(result);
        assert!(message.contains(expected), "payload {payload}: {message}");
    }

    let duplicate = [
        sse_line(json!({
            "choices": [{"delta": {"tool_calls": [{
                "index": 0,
                "id": "call_x",
                "function": {"name": "alpha", "arguments": "{}"}
            }]}}]
        })),
        sse_line(json!({
            "choices": [{"delta": {"tool_calls": [{
                "index": 1,
                "id": "call_x",
                "function": {"name": "beta", "arguments": "{}"}
            }]}}]
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();
    let (result, _) = run_stream(&duplicate);
    let message = protocol_message(result);
    assert!(message.contains("duplicate tool call id call_x"));

    let conflicting_id = [
        sse_line(json!({
            "choices": [{"delta": {"tool_calls": [{
                "index": 0,
                "id": "call_a",
                "function": {"name": "alpha", "arguments": "{}"}
            }]}}]
        })),
        sse_line(json!({
            "choices": [{"delta": {"tool_calls": [{
                "index": 0,
                "id": "call_b"
            }]}}]
        })),
        "data: [DONE]\n\n".to_owned(),
    ]
    .concat();
    let (result, _) = run_stream(&conflicting_id);
    let message = protocol_message(result);
    assert!(message.contains("changed id"));
}

#[test]
fn assembler_rejects_use_after_finish() {
    let raw = "data: {\"choices\":[]}\n\ndata: [DONE]\n\n";
    let mut assembler = StreamAssembler::new();
    let mut observer = RecordingObserver::default();
    assembler
        .feed_bytes(raw.as_bytes(), &mut observer)
        .expect("feed");
    assembler.finish().expect("finish");
    let message = protocol_message(assembler.feed_bytes(b"", &mut observer));
    assert!(message.contains("already finished"));
    let message = protocol_message(assembler.finish());
    assert!(message.contains("already finished"));
}
