use serde_json::{Map, Value};

pub const REDACTED: &str = "[REDACTED]";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Redactor {
    secrets: Vec<String>,
    max_secret_len: usize,
}

impl Redactor {
    pub fn new<I, S>(secrets: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut ordered: Vec<String> = secrets
            .into_iter()
            .map(|secret| secret.as_ref().to_owned())
            .filter(|secret| !secret.is_empty())
            .collect();
        ordered.sort_by(|left, right| right.len().cmp(&left.len()).then_with(|| left.cmp(right)));
        ordered.dedup();
        let max_secret_len = ordered.first().map(String::len).unwrap_or(0);
        Self {
            secrets: ordered,
            max_secret_len,
        }
    }

    pub fn for_session(api_token: &str, host_secrets: &[String]) -> Self {
        let mut secrets = Vec::with_capacity(host_secrets.len() + 1);
        secrets.push(api_token.to_owned());
        secrets.extend(host_secrets.iter().cloned());
        Self::new(secrets)
    }

    pub fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }

    pub fn max_secret_len(&self) -> usize {
        self.max_secret_len
    }

    pub fn secrets(&self) -> &[String] {
        &self.secrets
    }

    pub fn stream(&self) -> StreamRedactor {
        StreamRedactor::new(self.clone())
    }

    pub fn redact(&self, text: &str) -> String {
        if self.secrets.is_empty() || text.is_empty() {
            return text.to_owned();
        }
        let (output, consumed) = self.process(text, true);
        debug_assert_eq!(consumed, text.len());
        output
    }

    pub fn redact_value(&self, value: &Value) -> Value {
        if self.secrets.is_empty() {
            return value.clone();
        }
        match value {
            Value::String(text) => Value::String(self.redact(text)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|item| self.redact_value(item)).collect())
            }
            Value::Object(object) => {
                let mut redacted = Map::new();
                for (key, item) in object {
                    redacted.insert(self.redact(key), self.redact_value(item));
                }
                Value::Object(redacted)
            }
            other => {
                let text = other.to_string();
                let redacted = self.redact(&text);
                if redacted == text {
                    other.clone()
                } else {
                    Value::String(redacted)
                }
            }
        }
    }

    fn process(&self, text: &str, final_flush: bool) -> (String, usize) {
        let bytes = text.as_bytes();
        let mut output = String::with_capacity(text.len());
        let mut position = 0;
        while position < text.len() {
            let remaining = &bytes[position..];
            if !final_flush && self.has_pending_prefix(remaining) {
                break;
            }
            if let Some(length) = self.match_at(bytes, position) {
                output.push_str(REDACTED);
                position += length;
                continue;
            }
            let character = text[position..]
                .chars()
                .next()
                .expect("position is within text");
            output.push(character);
            position += character.len_utf8();
        }
        (output, position)
    }

    fn has_pending_prefix(&self, remaining: &[u8]) -> bool {
        self.secrets.iter().any(|secret| {
            let bytes = secret.as_bytes();
            bytes.len() > remaining.len() && bytes.starts_with(remaining)
        })
    }

    fn match_at(&self, bytes: &[u8], position: usize) -> Option<usize> {
        for secret in &self.secrets {
            let candidate = secret.as_bytes();
            if bytes.len() - position >= candidate.len()
                && &bytes[position..position + candidate.len()] == candidate
            {
                return Some(candidate.len());
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
pub struct StreamRedactor {
    redactor: Redactor,
    pending: String,
}

impl StreamRedactor {
    pub fn new(redactor: Redactor) -> Self {
        Self {
            redactor,
            pending: String::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.redactor.is_empty()
    }

    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    pub fn pending(&self) -> &str {
        &self.pending
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn push(&mut self, delta: &str) -> String {
        if delta.is_empty() {
            return String::new();
        }
        if self.redactor.is_empty() {
            return delta.to_owned();
        }
        self.pending.push_str(delta);
        let (output, consumed) = self.redactor.process(&self.pending, false);
        if consumed > 0 {
            self.pending.drain(..consumed);
        }
        output
    }

    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        if self.redactor.is_empty() {
            return std::mem::take(&mut self.pending);
        }
        let (output, consumed) = self.redactor.process(&self.pending, true);
        self.pending.drain(..consumed);
        output
    }
}
