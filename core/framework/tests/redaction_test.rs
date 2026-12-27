use framework_session::redaction::{REDACTED, Redactor, StreamRedactor};
use serde_json::json;

#[test]
fn redactor_replaces_api_token_and_host_secrets() {
    let redactor = Redactor::for_session("api-token-123", &["bridge-key".to_owned()]);
    assert_eq!(
        redactor.redact("api-token-123 and bridge-key and safe"),
        format!("{REDACTED} and {REDACTED} and safe")
    );
}

#[test]
fn redactor_ignores_empty_secrets_and_empty_text() {
    let redactor = Redactor::new(["", "token", ""]);
    assert_eq!(redactor.redact("plain token text"), format!("plain {REDACTED} text"));
    assert_eq!(redactor.redact(""), "");
    let empty = Redactor::new(Vec::<String>::new());
    assert_eq!(empty.redact("unchanged"), "unchanged");
    assert!(empty.is_empty());
    assert_eq!(empty.max_secret_len(), 0);
    assert_eq!(empty.redact_value(&json!({"a": "unchanged"})), json!({"a": "unchanged"}));
    let mut stream = empty.stream();
    assert_eq!(stream.push("immediate"), "immediate");
    assert_eq!(stream.finish(), "");
}

#[test]
fn redactor_redacts_longer_secret_before_shorter_overlapping_secret() {
    let redactor = Redactor::new(["abc", "abcdef"]);
    assert_eq!(redactor.redact("abcdef abc"), format!("{REDACTED} {REDACTED}"));
    assert_eq!(redactor.redact("xabcdefy"), format!("x{REDACTED}y"));
}

#[test]
fn redactor_handles_multiple_overlapping_secrets_without_leaking_any() {
    let redactor = Redactor::new(["secret", "secret-key", "key"]);
    let redacted = redactor.redact("secret-key secret key");
    assert!(!redacted.contains("secret"));
    assert!(!redacted.contains("key"));
    assert_eq!(redacted, format!("{REDACTED} {REDACTED} {REDACTED}"));
    let adjacent = Redactor::new(["ab", "bc"]).redact("abc");
    assert_eq!(adjacent, format!("{REDACTED}c"));
    assert!(!adjacent.contains("ab"));
    assert!(!adjacent.contains("bc"));
}

#[test]
fn redactor_redacts_json_strings_and_keys_recursively() {
    let redactor = Redactor::new(["token-value"]);
    let value = json!({
        "token-value": ["safe", {"nested": "token-value"}],
        "count": 3
    });
    let redacted = redactor.redact_value(&value);
    assert_eq!(
        redacted,
        json!({
            "[REDACTED]": ["safe", {"nested": "[REDACTED]"}],
            "count": 3
        })
    );
    let numeric = Redactor::new(["42"]).redact_value(&json!({"count": 42, "other": 7}));
    assert_eq!(numeric, json!({"count": "[REDACTED]", "other": 7}));
}

#[test]
fn stream_redactor_holds_only_bounded_secret_prefix() {
    let redactor = Redactor::new(["secret"]);
    assert_eq!(redactor.max_secret_len(), 6);
    let mut stream = redactor.stream();
    assert_eq!(stream.push("hello se"), "hello ");
    assert_eq!(stream.pending(), "se");
    assert_eq!(stream.push("cre"), "");
    assert_eq!(stream.pending_len(), 5);
    assert!(stream.pending_len() < redactor.max_secret_len());
    assert_eq!(stream.push("t!"), format!("{REDACTED}!"));
    assert_eq!(stream.pending_len(), 0);
}

#[test]
fn stream_redactor_redacts_secret_split_across_arbitrary_deltas() {
    let secret = "api-secret-token";
    let redactor = Redactor::new([secret]);
    for split in 1..secret.len() {
        let mut stream = redactor.stream();
        let mut rendered = String::new();
        rendered.push_str(&stream.push("before "));
        rendered.push_str(&stream.push(&secret[..split]));
        rendered.push_str(&stream.push(&secret[split..]));
        rendered.push_str(&stream.push(" after"));
        rendered.push_str(&stream.finish());
        assert_eq!(rendered, format!("before {REDACTED} after"));
        assert_eq!(stream.pending_len(), 0);
    }
    let mut stream: StreamRedactor = redactor.stream();
    let mut rendered = String::new();
    for character in "a api-secret-token b".chars() {
        rendered.push_str(&stream.push(&character.to_string()));
    }
    rendered.push_str(&stream.finish());
    assert_eq!(rendered, format!("a {REDACTED} b"));
    assert!(!rendered.contains(secret));
}

#[test]
fn stream_redactor_waits_for_longer_overlapping_secret() {
    let mut stream = Redactor::new(["abc", "abcdef"]).stream();
    assert_eq!(stream.push("ab"), "");
    assert_eq!(stream.push("c"), "");
    assert_eq!(stream.pending_len(), 3);
    assert_eq!(stream.push("def"), REDACTED);
    assert_eq!(stream.pending_len(), 0);
}

#[test]
fn stream_redactor_flushes_held_text_at_finish() {
    let mut stream = Redactor::new(["abc", "abcdef"]).stream();
    assert_eq!(stream.push("abcde"), "");
    assert_eq!(stream.pending_len(), 5);
    assert_eq!(stream.finish(), format!("{REDACTED}de"));
    assert_eq!(stream.pending_len(), 0);
    assert_eq!(stream.finish(), "");
}
