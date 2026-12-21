use framework::{
    AgentError, CancellationToken, HttpStatusClass, TransportKind, redact_excerpt, redact_secret,
    redact_secrets, strip_url_userinfo,
};

#[test]
fn http_status_classes_cover_reference_mapping() {
    assert_eq!(HttpStatusClass::from_status(400), HttpStatusClass::BadRequest);
    assert_eq!(
        HttpStatusClass::from_status(401),
        HttpStatusClass::Unauthorized
    );
    assert_eq!(
        HttpStatusClass::from_status(402),
        HttpStatusClass::PaymentRequired
    );
    assert_eq!(HttpStatusClass::from_status(403), HttpStatusClass::Forbidden);
    assert_eq!(HttpStatusClass::from_status(404), HttpStatusClass::NotFound);
    assert_eq!(HttpStatusClass::from_status(410), HttpStatusClass::Gone);
    assert_eq!(
        HttpStatusClass::from_status(413),
        HttpStatusClass::PayloadTooLarge
    );
    assert_eq!(
        HttpStatusClass::from_status(429),
        HttpStatusClass::RateLimited
    );
    assert_eq!(
        HttpStatusClass::from_status(418),
        HttpStatusClass::ClientError
    );
    assert_eq!(
        HttpStatusClass::from_status(500),
        HttpStatusClass::ServerError
    );
    assert_eq!(
        HttpStatusClass::from_status(503),
        HttpStatusClass::ServerError
    );
    assert_eq!(
        HttpStatusClass::from_status(302),
        HttpStatusClass::Unexpected
    );
    assert_eq!(HttpStatusClass::from_status(200), HttpStatusClass::Unexpected);

    assert_eq!(HttpStatusClass::RateLimited.as_str(), "rate-limited");
    assert_eq!(HttpStatusClass::ClientError.as_str(), "client-error");
    assert_eq!(HttpStatusClass::ServerError.as_str(), "server-error");
    assert_eq!(HttpStatusClass::Unexpected.as_str(), "unexpected");
}

#[test]
fn error_helpers_construct_structured_variants() {
    let http = AgentError::http(
        429,
        Some("2".to_owned()),
        Some("1500".to_owned()),
        Some("log-1".to_owned()),
        Some("slow down".to_owned()),
    );
    match &http {
        AgentError::Http {
            status,
            class,
            retry_after,
            retry_after_ms,
            log_id,
            body_excerpt,
        } => {
            assert_eq!(*status, 429);
            assert_eq!(*class, HttpStatusClass::RateLimited);
            assert_eq!(retry_after.as_deref(), Some("2"));
            assert_eq!(retry_after_ms.as_deref(), Some("1500"));
            assert_eq!(log_id.as_deref(), Some("log-1"));
            assert_eq!(body_excerpt.as_deref(), Some("slow down"));
        }
        other => panic!("expected HTTP error, got {other:?}"),
    }

    let display = http.to_string();
    assert!(display.contains("HTTP 429"));
    assert!(display.contains("rate-limited"));
    assert!(display.contains("slow down"));
    assert!(display.contains("log-1"));
    assert!(display.contains("retry-after: 2"));
    assert!(display.contains("retry-after-ms: 1500"));

    let transport = AgentError::transport(TransportKind::Connect, "connection refused");
    assert_eq!(transport.to_string(), "transport error (connect): connection refused");
    assert_eq!(AgentError::config("bad").to_string(), "config error: bad");
    assert_eq!(
        AgentError::protocol("bad stream").to_string(),
        "protocol error: bad stream"
    );
    assert_eq!(
        AgentError::context("too large").to_string(),
        "context error: too large"
    );
    let cancelled = AgentError::cancelled();
    assert!(cancelled.is_cancelled());
    assert_eq!(cancelled.to_string(), "cancelled");
    assert!(!transport.is_cancelled());
}

#[test]
fn transport_error_output_is_secret_safe() {
    let raw = "request failed for token abc123 at https://user:pass@example.test/v1";
    let safe = strip_url_userinfo(&redact_secret(raw, "abc123"));
    let error = AgentError::transport(TransportKind::Connect, safe);
    let rendered = format!("{error} {error:?}");
    assert!(!rendered.contains("abc123"));
    assert!(!rendered.contains("user:pass"));
    assert!(rendered.contains("***"));
    assert!(rendered.contains("https://example.test/v1"));
}

#[test]
fn secret_redaction_handles_multiple_and_overlapping_secrets() {
    assert_eq!(redact_secret("a token_1 b token_1", "token_1"), "a *** b ***");
    assert_eq!(redact_secret("unchanged", ""), "unchanged");
    assert_eq!(
        redact_secrets("abcdef abc", &["abc", "abcdef"]),
        "*** ***"
    );
    assert_eq!(redact_secrets("no secrets", &["", "missing"]), "no secrets");
}

#[test]
fn url_userinfo_is_stripped_from_embedded_urls() {
    assert_eq!(
        strip_url_userinfo("https://user:pass@example.test/v1?x=1"),
        "https://example.test/v1?x=1"
    );
    assert_eq!(
        strip_url_userinfo("https://example.test/v1"),
        "https://example.test/v1"
    );
    assert_eq!(strip_url_userinfo("plain text"), "plain text");
    assert_eq!(
        strip_url_userinfo("a https://u:p@one.test/x b https://u2@two.test/y"),
        "a https://one.test/x b https://two.test/y"
    );
}

#[test]
fn error_excerpts_redact_and_truncate_utf8_safely() {
    let body = b"authorization token sk-secret and https://u:p@example.test/v1";
    let excerpt = redact_excerpt(body, &["sk-secret"], 4096);
    assert!(!excerpt.contains("sk-secret"));
    assert!(!excerpt.contains("u:p"));
    assert!(excerpt.contains("***"));
    assert!(excerpt.contains("https://example.test/v1"));
    assert!(!excerpt.contains("truncated"));

    let text = "aéééé";
    let excerpt = redact_excerpt(text.as_bytes(), &[], 4);
    assert_eq!(excerpt, "aé…<truncated>");
    assert!(!excerpt.contains('\u{FFFD}'));

    let excerpt = redact_excerpt(b"sk-secret-123", &["sk-secret"], 4);
    assert_eq!(excerpt, "***-…<truncated>");
    assert!(!excerpt.contains("sk-se"));

    assert_eq!(redact_excerpt(b"", &["sk-secret"], 4), "");
    assert_eq!(redact_excerpt(b"abc", &[], 4), "abc");
    assert_eq!(redact_excerpt(b"abcd", &[], 0), "…<truncated>");
}

#[test]
fn cancellation_token_shares_state_across_clones() {
    let first = CancellationToken::new();
    let second = first.clone();
    let other = CancellationToken::new();
    assert!(!first.is_cancelled());
    assert!(!second.is_cancelled());
    assert!(!other.is_cancelled());

    first.cancel();
    assert!(first.is_cancelled());
    assert!(second.is_cancelled());
    assert!(!other.is_cancelled());

    let default = CancellationToken::default();
    assert!(!default.is_cancelled());
}

#[test]
fn cancellation_token_crosses_threads() {
    let token = CancellationToken::new();
    let worker_token = token.clone();
    let handle = std::thread::spawn(move || {
        worker_token.cancel();
    });
    handle.join().expect("worker thread finishes");
    assert!(token.is_cancelled());
}
