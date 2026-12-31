use std::collections::HashSet;

use serde_json::Value;

use crate::error::ApiError;

pub const MAX_EVENT_RECORD_BYTES: usize = 1024 * 1024;
pub const MAX_EVENT_NAME_BYTES: usize = 128;
pub const MAX_EVENT_ID_BYTES: usize = 256;
pub const MAX_EVENT_CURSOR_BYTES: usize = 256;
pub const MAX_EVENT_TIMESTAMP_BYTES: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct EventDefinitions {
    names: HashSet<String>,
}

impl EventDefinitions {
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }
}

pub fn parse_events_json(events_json: Option<&str>) -> Result<EventDefinitions, ApiError> {
    let Some(events_json) = events_json else {
        return Ok(EventDefinitions::default());
    };
    if events_json.trim().is_empty() {
        return Ok(EventDefinitions::default());
    }
    let value: Value = serde_json::from_str(events_json)
        .map_err(|error| ApiError::config(format!("invalid events: {error}")))?;
    let entries = value
        .as_array()
        .ok_or_else(|| ApiError::config("invalid events: top-level value must be an array"))?;
    let mut definitions = EventDefinitions::default();
    for (index, entry) in entries.iter().enumerate() {
        let object = entry.as_object().ok_or_else(|| {
            ApiError::config(format!("invalid events: entry {index} must be an object"))
        })?;
        let name = match object.get("name") {
            Some(Value::String(name)) => name,
            Some(_) => {
                return Err(ApiError::config(format!(
                    "invalid events: entry {index} name must be a string"
                )));
            }
            None => {
                return Err(ApiError::config(format!(
                    "invalid events: entry {index} is missing required field 'name'"
                )));
            }
        };
        if name.trim().is_empty() {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} name must not be empty"
            )));
        }
        if name.len() > MAX_EVENT_NAME_BYTES {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} name is too long"
            )));
        }
        if name.as_bytes().contains(&0) {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} name must not contain NUL"
            )));
        }
        if !definitions.names.insert(name.clone()) {
            return Err(ApiError::config(format!(
                "invalid events: duplicate event name '{name}'"
            )));
        }
    }
    Ok(definitions)
}

pub fn validate_publish_record(
    record_json: &str,
    events: &EventDefinitions,
) -> Result<(), ApiError> {
    if record_json.len() > MAX_EVENT_RECORD_BYTES {
        return Err(ApiError::invalid_argument(
            "invalid event record: exceeds maximum size",
        ));
    }
    let value: Value = serde_json::from_str(record_json)
        .map_err(|error| ApiError::invalid_argument(format!("invalid event record: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| ApiError::invalid_argument("invalid event record: must be an object"))?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "eventId" | "name" | "timestamp" | "data" | "cursor"
        ) {
            return Err(ApiError::invalid_argument(format!(
                "invalid event record: unknown field '{key}'"
            )));
        }
    }
    let event_id = required_string(object, "eventId")?;
    validate_bounded_string("eventId", event_id, MAX_EVENT_ID_BYTES)?;
    let name = required_string(object, "name")?;
    validate_bounded_string("name", name, MAX_EVENT_NAME_BYTES)?;
    let timestamp = required_string(object, "timestamp")?;
    validate_bounded_string("timestamp", timestamp, MAX_EVENT_TIMESTAMP_BYTES)?;
    match object.get("data") {
        Some(Value::Object(_)) => {}
        Some(_) => {
            return Err(ApiError::invalid_argument(
                "invalid event record: data must be an object",
            ));
        }
        None => {
            return Err(ApiError::invalid_argument(
                "invalid event record: missing required field 'data'",
            ));
        }
    }
    if let Some(cursor) = object.get("cursor") {
        let cursor = cursor.as_str().ok_or_else(|| {
            ApiError::invalid_argument("invalid event record: cursor must be a string")
        })?;
        validate_bounded_string("cursor", cursor, MAX_EVENT_CURSOR_BYTES)?;
    }
    if !events.contains(name) {
        return Err(ApiError::invalid_argument(format!(
            "invalid event record: event name '{name}' is not registered"
        )));
    }
    Ok(())
}

fn required_string<'a>(
    object: &'a serde_json::Map<String, Value>,
    field: &str,
) -> Result<&'a str, ApiError> {
    match object.get(field) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(ApiError::invalid_argument(format!(
            "invalid event record: {field} must be a string"
        ))),
        None => Err(ApiError::invalid_argument(format!(
            "invalid event record: missing required field '{field}'"
        ))),
    }
}

fn validate_bounded_string(field: &str, value: &str, max_bytes: usize) -> Result<(), ApiError> {
    if value.trim().is_empty() {
        return Err(ApiError::invalid_argument(format!(
            "invalid event record: {field} must not be empty"
        )));
    }
    if value.len() > max_bytes {
        return Err(ApiError::invalid_argument(format!(
            "invalid event record: {field} is too long"
        )));
    }
    if value.as_bytes().contains(&0) {
        return Err(ApiError::invalid_argument(format!(
            "invalid event record: {field} must not contain NUL"
        )));
    }
    Ok(())
}
