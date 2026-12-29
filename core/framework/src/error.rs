use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Timeout,
    Reset,
    Connect,
    Dns,
    Tls,
    Aborted,
    Other,
}

impl TransportKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Reset => "reset",
            Self::Connect => "connect",
            Self::Dns => "dns",
            Self::Tls => "tls",
            Self::Aborted => "aborted",
            Self::Other => "other",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpStatusClass {
    BadRequest,
    Unauthorized,
    PaymentRequired,
    Forbidden,
    NotFound,
    Gone,
    PayloadTooLarge,
    RateLimited,
    ClientError,
    ServerError,
    Unexpected,
}

impl HttpStatusClass {
    pub fn from_status(status: u16) -> Self {
        match status {
            400 => Self::BadRequest,
            401 => Self::Unauthorized,
            402 => Self::PaymentRequired,
            403 => Self::Forbidden,
            404 => Self::NotFound,
            410 => Self::Gone,
            413 => Self::PayloadTooLarge,
            429 => Self::RateLimited,
            400..=499 => Self::ClientError,
            500..=599 => Self::ServerError,
            _ => Self::Unexpected,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadRequest => "bad-request",
            Self::Unauthorized => "unauthorized",
            Self::PaymentRequired => "payment-required",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not-found",
            Self::Gone => "gone",
            Self::PayloadTooLarge => "payload-too-large",
            Self::RateLimited => "rate-limited",
            Self::ClientError => "client-error",
            Self::ServerError => "server-error",
            Self::Unexpected => "unexpected",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgentError {
    Config {
        message: String,
    },
    Transport {
        kind: TransportKind,
        message: String,
    },
    Http {
        status: u16,
        class: HttpStatusClass,
        retry_after: Option<String>,
        retry_after_ms: Option<String>,
        log_id: Option<String>,
        body_excerpt: Option<String>,
    },
    Protocol {
        message: String,
    },
    Context {
        message: String,
    },
    ExternalMessage {
        message: String,
    },
    Acknowledge {
        message: String,
    },
    Cancelled,
}

impl AgentError {
    pub fn config(message: impl Into<String>) -> Self {
        Self::Config {
            message: message.into(),
        }
    }

    pub fn transport(kind: TransportKind, message: impl Into<String>) -> Self {
        Self::Transport {
            kind,
            message: message.into(),
        }
    }

    pub fn http(
        status: u16,
        retry_after: Option<String>,
        retry_after_ms: Option<String>,
        log_id: Option<String>,
        body_excerpt: Option<String>,
    ) -> Self {
        Self::Http {
            status,
            class: HttpStatusClass::from_status(status),
            retry_after,
            retry_after_ms,
            log_id,
            body_excerpt,
        }
    }

    pub fn protocol(message: impl Into<String>) -> Self {
        Self::Protocol {
            message: message.into(),
        }
    }

    pub fn context(message: impl Into<String>) -> Self {
        Self::Context {
            message: message.into(),
        }
    }

    pub fn external_message(message: impl Into<String>) -> Self {
        Self::ExternalMessage {
            message: message.into(),
        }
    }

    pub fn acknowledge(message: impl Into<String>) -> Self {
        Self::Acknowledge {
            message: message.into(),
        }
    }

    pub fn cancelled() -> Self {
        Self::Cancelled
    }

    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled)
    }
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config { message } => write!(f, "config error: {message}"),
            Self::Transport { kind, message } => {
                write!(f, "transport error ({}): {message}", kind.as_str())
            }
            Self::Http {
                status,
                class,
                retry_after,
                retry_after_ms,
                log_id,
                body_excerpt,
            } => {
                write!(f, "HTTP {status} ({})", class.as_str())?;
                if let Some(excerpt) = body_excerpt {
                    if !excerpt.is_empty() {
                        write!(f, ": {excerpt}")?;
                    }
                }
                if let Some(log_id) = log_id {
                    if !log_id.is_empty() {
                        write!(f, " [log-id: {log_id}]")?;
                    }
                }
                if let Some(retry_after) = retry_after {
                    write!(f, " [retry-after: {retry_after}]")?;
                }
                if let Some(retry_after_ms) = retry_after_ms {
                    write!(f, " [retry-after-ms: {retry_after_ms}]")?;
                }
                Ok(())
            }
            Self::Protocol { message } => write!(f, "protocol error: {message}"),
            Self::Context { message } => write!(f, "context error: {message}"),
            Self::ExternalMessage { message } => {
                write!(f, "external message: {message}")
            }
            Self::Acknowledge { message } => {
                write!(f, "acknowledge external message: {message}")
            }
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for AgentError {}

pub fn redact_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        return text.to_owned();
    }
    text.replace(secret, "***")
}

pub fn redact_secrets(text: &str, secrets: &[&str]) -> String {
    let mut ordered: Vec<&str> = secrets
        .iter()
        .copied()
        .filter(|secret| !secret.is_empty())
        .collect();
    ordered.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
    ordered.dedup();
    let mut result = text.to_owned();
    for secret in ordered {
        if result.contains(secret) {
            result = result.replace(secret, "***");
        }
    }
    result
}

pub fn strip_url_userinfo(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(separator) = rest.find("://") {
        let (before, after) = rest.split_at(separator + 3);
        result.push_str(before);
        let mut at = None;
        for (index, character) in after.char_indices() {
            if character == '@' {
                at = Some(index);
                break;
            }
            if character == '/' || character == '?' || character == '#' || character.is_whitespace()
            {
                break;
            }
        }
        match at {
            Some(index) => rest = &after[index + 1..],
            None => {
                result.push_str(after);
                rest = "";
                break;
            }
        }
    }
    result.push_str(rest);
    result
}

pub fn redact_excerpt(bytes: &[u8], secrets: &[&str], max_bytes: usize) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let raw = String::from_utf8_lossy(bytes);
    let redacted = strip_url_userinfo(&redact_secrets(&raw, secrets));
    let truncated = redacted.len() > max_bytes;
    let mut excerpt = truncate_utf8(&redacted, max_bytes).to_owned();
    if truncated {
        excerpt.push_str("…<truncated>");
    }
    excerpt
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
