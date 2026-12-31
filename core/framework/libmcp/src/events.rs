use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rmcp::model::{CustomResult, ErrorCode, ErrorData};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::error::ApiError;
use crate::tools::CallbackGate;

pub const EVENTS_EXTENSION: &str = "io.modelcontextprotocol/events";
pub const EVENTS_LIST_METHOD: &str = "events/list";
pub const EVENTS_STREAM_METHOD: &str = "events/stream";
pub const EVENTS_EVENT_METHOD: &str = "notifications/events/event";
pub const EVENTS_ACTIVE_METHOD: &str = "notifications/events/active";
pub const EVENTS_HEARTBEAT_METHOD: &str = "notifications/events/heartbeat";
pub const EVENTS_TERMINATED_METHOD: &str = "notifications/events/terminated";
pub const SUBSCRIPTION_ID_META_KEY: &str = "io.modelcontextprotocol/subscriptionId";
pub const HEARTBEAT_INTERVAL_MS: u64 = 30_000;
pub const MAX_EVENT_DEFINITIONS: usize = 256;
pub const MAX_EVENT_RECORD_BYTES: usize = 1024 * 1024;
pub const MAX_EVENT_NAME_BYTES: usize = 128;
pub const MAX_EVENT_DESCRIPTION_BYTES: usize = 1024;
pub const MAX_EVENT_ID_BYTES: usize = 256;
pub const MAX_EVENT_CURSOR_BYTES: usize = 256;
pub const MAX_EVENT_TIMESTAMP_BYTES: usize = 64;
pub const MAX_EVENT_SCHEMA_BYTES: usize = 64 * 1024;
pub const MAX_EVENT_ARGUMENT_BYTES: usize = 64 * 1024;
pub const MAX_EVENTS_PER_SUBSCRIBER: usize = 256;
pub const MAX_STREAM_SUBSCRIBERS: usize = 64;
pub const MAX_EVENT_MAX_AGE_MS: u64 = 86_400_000;
pub const MAX_REPLAY_RESULT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_REPLAY_EVENTS_PER_PAGE: usize = 256;
pub const MAX_REPLAY_EVENTS: usize = 1024;
pub const MAX_REPLAY_PAGES: usize = 16;
pub const EVENT_NOT_FOUND_CODE: i32 = -32023;
pub const TOO_MANY_SUBSCRIBERS_CODE: i32 = -32024;
pub const EVENT_CANCELLED_CODE: i32 = -32800;
pub const EVENT_TERMINATED_CODE: i32 = -32603;

#[derive(Debug, Clone, PartialEq)]
pub struct EventTypeDefinition {
    pub name: String,
    pub description: String,
    pub delivery: Vec<String>,
    pub input_schema: Map<String, Value>,
    pub payload_schema: Option<Map<String, Value>>,
}

impl EventTypeDefinition {
    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("name".to_owned(), json!(self.name));
        object.insert("description".to_owned(), json!(self.description));
        object.insert("delivery".to_owned(), json!(self.delivery));
        object.insert("inputSchema".to_owned(), Value::Object(self.input_schema.clone()));
        if let Some(payload_schema) = &self.payload_schema {
            object.insert(
                "payloadSchema".to_owned(),
                Value::Object(payload_schema.clone()),
            );
        }
        Value::Object(object)
    }
}

#[derive(Debug, Clone, Default)]
pub struct EventDefinitions {
    definitions: Vec<EventTypeDefinition>,
    names: HashSet<String>,
}

impl EventDefinitions {
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    pub fn definitions(&self) -> &[EventTypeDefinition] {
        &self.definitions
    }

    pub fn list_result(&self) -> Value {
        json!({
            "resultType": "complete",
            "events": self
                .definitions()
                .iter()
                .map(EventTypeDefinition::to_json)
                .collect::<Vec<_>>(),
        })
    }

    pub fn extension_value(&self) -> Value {
        let types = self
            .definitions()
            .iter()
            .map(|definition| json!(definition.name))
            .collect::<Vec<_>>();
        json!({
            "events": {
                "types": types,
            },
        })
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
    if entries.len() > MAX_EVENT_DEFINITIONS {
        return Err(ApiError::config("invalid events: too many event definitions"));
    }
    let mut definitions = EventDefinitions::default();
    for (index, entry) in entries.iter().enumerate() {
        let definition = parse_definition_entry(index, entry)?;
        if !definitions.names.insert(definition.name.clone()) {
            return Err(ApiError::config(format!(
                "invalid events: duplicate event name '{}'",
                definition.name
            )));
        }
        definitions.definitions.push(definition);
    }
    Ok(definitions)
}

fn parse_definition_entry(index: usize, entry: &Value) -> Result<EventTypeDefinition, ApiError> {
    let object = entry.as_object().ok_or_else(|| {
        ApiError::config(format!("invalid events: entry {index} must be an object"))
    })?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "name" | "description" | "delivery" | "inputSchema" | "payloadSchema"
        ) {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} has unknown field '{key}'"
            )));
        }
    }
    let name = required_definition_string(object, index, "name")?;
    validate_definition_string(index, "name", name, MAX_EVENT_NAME_BYTES)?;
    let description = required_definition_string(object, index, "description")?;
    validate_definition_string(
        index,
        "description",
        description,
        MAX_EVENT_DESCRIPTION_BYTES,
    )?;
    let delivery = parse_delivery(object, index)?;
    let input_schema = required_schema(object, index, "inputSchema")?;
    let payload_schema = match object.get("payloadSchema") {
        None => None,
        Some(Value::Object(schema)) => {
            validate_schema_size(index, "payloadSchema", schema)?;
            Some(schema.clone())
        }
        Some(_) => {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} payloadSchema must be an object"
            )));
        }
    };
    Ok(EventTypeDefinition {
        name: name.to_owned(),
        description: description.to_owned(),
        delivery,
        input_schema,
        payload_schema,
    })
}

fn required_definition_string<'a>(
    object: &'a Map<String, Value>,
    index: usize,
    field: &str,
) -> Result<&'a str, ApiError> {
    match object.get(field) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(ApiError::config(format!(
            "invalid events: entry {index} {field} must be a string"
        ))),
        None => Err(ApiError::config(format!(
            "invalid events: entry {index} is missing required field '{field}'"
        ))),
    }
}

fn validate_definition_string(
    index: usize,
    field: &str,
    value: &str,
    max_bytes: usize,
) -> Result<(), ApiError> {
    if value.trim().is_empty() {
        return Err(ApiError::config(format!(
            "invalid events: entry {index} {field} must not be empty"
        )));
    }
    if value.len() > max_bytes {
        return Err(ApiError::config(format!(
            "invalid events: entry {index} {field} is too long"
        )));
    }
    if value.as_bytes().contains(&0) {
        return Err(ApiError::config(format!(
            "invalid events: entry {index} {field} must not contain NUL"
        )));
    }
    Ok(())
}

fn parse_delivery(object: &Map<String, Value>, index: usize) -> Result<Vec<String>, ApiError> {
    let Some(value) = object.get("delivery") else {
        return Ok(vec!["push".to_owned()]);
    };
    let entries = value.as_array().ok_or_else(|| {
        ApiError::config(format!(
            "invalid events: entry {index} delivery must be an array"
        ))
    })?;
    if entries.is_empty() {
        return Err(ApiError::config(format!(
            "invalid events: entry {index} delivery must not be empty"
        )));
    }
    let mut seen = HashSet::new();
    let mut delivery = Vec::with_capacity(entries.len());
    for entry in entries {
        let mode = entry.as_str().ok_or_else(|| {
            ApiError::config(format!(
                "invalid events: entry {index} delivery entries must be strings"
            ))
        })?;
        if mode != "push" {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} delivery mode '{mode}' is not supported"
            )));
        }
        if !seen.insert(mode.to_owned()) {
            return Err(ApiError::config(format!(
                "invalid events: entry {index} delivery contains duplicate mode '{mode}'"
            )));
        }
        delivery.push(mode.to_owned());
    }
    Ok(delivery)
}

fn required_schema(
    object: &Map<String, Value>,
    index: usize,
    field: &str,
) -> Result<Map<String, Value>, ApiError> {
    match object.get(field) {
        Some(Value::Object(schema)) => {
            validate_schema_size(index, field, schema)?;
            Ok(schema.clone())
        }
        Some(_) => Err(ApiError::config(format!(
            "invalid events: entry {index} {field} must be an object"
        ))),
        None => Err(ApiError::config(format!(
            "invalid events: entry {index} is missing required field '{field}'"
        ))),
    }
}

fn validate_schema_size(
    index: usize,
    field: &str,
    schema: &Map<String, Value>,
) -> Result<(), ApiError> {
    let encoded = serde_json::to_vec(schema)
        .map_err(|error| ApiError::config(format!("invalid events: entry {index} {field}: {error}")))?;
    if encoded.len() > MAX_EVENT_SCHEMA_BYTES {
        return Err(ApiError::config(format!(
            "invalid events: entry {index} {field} is too large"
        )));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventRecord {
    event_id: String,
    name: String,
    timestamp: String,
    cursor: String,
    data: Map<String, Value>,
}

impl EventRecord {
    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn timestamp(&self) -> &str {
        &self.timestamp
    }

    pub fn cursor(&self) -> &str {
        &self.cursor
    }

    pub fn data(&self) -> Value {
        Value::Object(self.data.clone())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "eventId": self.event_id,
            "name": self.name,
            "timestamp": self.timestamp,
            "data": Value::Object(self.data.clone()),
            "cursor": self.cursor,
        })
    }
}

pub fn parse_event_record(
    record_json: &str,
    definitions: &EventDefinitions,
) -> Result<EventRecord, ApiError> {
    let context = "invalid event record";
    if record_json.len() > MAX_EVENT_RECORD_BYTES {
        return Err(ApiError::invalid_argument(format!(
            "{context}: exceeds maximum size"
        )));
    }
    let value: Value = serde_json::from_str(record_json)
        .map_err(|error| ApiError::invalid_argument(format!("{context}: {error}")))?;
    parse_record_value(&value, definitions, context).map_err(ApiError::invalid_argument)
}

fn parse_record_value(
    value: &Value,
    definitions: &EventDefinitions,
    context: &str,
) -> Result<EventRecord, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context}: must be an object"))?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "eventId" | "name" | "timestamp" | "data" | "cursor"
        ) {
            return Err(format!("{context}: unknown field '{key}'"));
        }
    }
    let event_id = required_record_string(object, context, "eventId")?;
    validate_record_string(context, "eventId", event_id, MAX_EVENT_ID_BYTES)?;
    let name = required_record_string(object, context, "name")?;
    validate_record_string(context, "name", name, MAX_EVENT_NAME_BYTES)?;
    let timestamp = required_record_string(object, context, "timestamp")?;
    validate_record_string(context, "timestamp", timestamp, MAX_EVENT_TIMESTAMP_BYTES)?;
    let data = match object.get("data") {
        Some(Value::Object(data)) => data.clone(),
        Some(_) => return Err(format!("{context}: data must be an object")),
        None => return Err(format!("{context}: missing required field 'data'")),
    };
    let cursor = match object.get("cursor") {
        None => event_id.to_owned(),
        Some(Value::String(cursor)) => {
            validate_record_string(context, "cursor", cursor, MAX_EVENT_CURSOR_BYTES)?;
            cursor.clone()
        }
        Some(_) => return Err(format!("{context}: cursor must be a string")),
    };
    if !definitions.contains(name) {
        return Err(format!(
            "{context}: event name '{name}' is not registered"
        ));
    }
    Ok(EventRecord {
        event_id: event_id.to_owned(),
        name: name.to_owned(),
        timestamp: timestamp.to_owned(),
        cursor,
        data,
    })
}

fn required_record_string<'a>(
    object: &'a Map<String, Value>,
    context: &str,
    field: &str,
) -> Result<&'a str, String> {
    match object.get(field) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(format!("{context}: {field} must be a string")),
        None => Err(format!("{context}: missing required field '{field}'")),
    }
}

fn validate_record_string(
    context: &str,
    field: &str,
    value: &str,
    max_bytes: usize,
) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{context}: {field} must not be empty"));
    }
    if value.len() > max_bytes {
        return Err(format!("{context}: {field} is too long"));
    }
    if value.as_bytes().contains(&0) {
        return Err(format!("{context}: {field} must not contain NUL"));
    }
    Ok(())
}

fn validate_cursor_value(context: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{context}: cursor must not be empty"));
    }
    if value.len() > MAX_EVENT_CURSOR_BYTES {
        return Err(format!("{context}: cursor is too long"));
    }
    if value.as_bytes().contains(&0) {
        return Err(format!("{context}: cursor must not contain NUL"));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct SubscriptionFilter {
    name: String,
    arguments: Map<String, Value>,
}

impl SubscriptionFilter {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn arguments(&self) -> &Map<String, Value> {
        &self.arguments
    }

    pub fn matches(&self, record: &EventRecord) -> bool {
        if record.name != self.name {
            return false;
        }
        self.arguments.iter().all(|(key, expected)| {
            record
                .data
                .get(key)
                .is_some_and(|actual| json_values_equal(actual, expected))
        })
    }
}

fn json_values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => {
            if let (Some(left), Some(right)) = (left.as_i64(), right.as_i64()) {
                return left == right;
            }
            if let (Some(left), Some(right)) = (left.as_u64(), right.as_u64()) {
                return left == right;
            }
            left.as_f64() == right.as_f64()
        }
        _ => left == right,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamRequest {
    pub filter: SubscriptionFilter,
    pub cursor: Option<String>,
    pub max_age_ms: Option<u64>,
}

pub fn parse_events_list_params(params: Option<&Value>) -> Result<(), ErrorData> {
    let Some(params) = params else {
        return Ok(());
    };
    let Some(params) = params.as_object() else {
        return Err(invalid_params("events/list params must be an object"));
    };
    for key in params.keys() {
        if key != "cursor" {
            return Err(invalid_params(
                "events/list params contains an unknown field",
            ));
        }
    }
    if let Some(cursor) = params.get("cursor") {
        if !cursor.is_string() {
            return Err(invalid_params("events/list cursor must be a string"));
        }
        return Err(invalid_params("events/list cursor is unknown"));
    }
    Ok(())
}

pub fn parse_events_stream_params(
    params: Option<&Value>,
    definitions: &EventDefinitions,
) -> Result<StreamRequest, ErrorData> {
    let params = params
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_params("events/stream params must be an object"))?;
    for key in params.keys() {
        if !matches!(key.as_str(), "name" | "arguments" | "cursor" | "maxAgeMs") {
            return Err(invalid_params(
                "events/stream params contains an unknown field",
            ));
        }
    }
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_params("events/stream name must be a string"))?;
    if !definitions.contains(name) {
        return Err(ErrorData::new(
            ErrorCode(EVENT_NOT_FOUND_CODE),
            "unknown event type",
            None,
        ));
    }
    let arguments = params
        .get("arguments")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid_params("events/stream arguments must be an object"))?;
    let encoded = serde_json::to_vec(arguments)
        .map_err(|_| invalid_params("events/stream arguments cannot be encoded"))?;
    if encoded.len() > MAX_EVENT_ARGUMENT_BYTES {
        return Err(invalid_params("events/stream arguments are too large"));
    }
    for key in arguments.keys() {
        if key.as_bytes().contains(&0) {
            return Err(invalid_params("events/stream arguments contain NUL"));
        }
    }
    let cursor = match params.get("cursor") {
        None | Some(Value::Null) => None,
        Some(Value::String(cursor)) => {
            validate_cursor_value("invalid events/stream", cursor).map_err(invalid_params)?;
            Some(cursor.clone())
        }
        Some(_) => return Err(invalid_params("cursor must be a string or null")),
    };
    let max_age_ms = match params.get("maxAgeMs") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let number = value
                .as_u64()
                .ok_or_else(|| invalid_params("maxAgeMs must be a non-negative integer"))?;
            if number > MAX_EVENT_MAX_AGE_MS {
                return Err(invalid_params("maxAgeMs exceeds the maximum"));
            }
            Some(number)
        }
    };
    Ok(StreamRequest {
        filter: SubscriptionFilter {
            name: name.to_owned(),
            arguments: arguments.clone(),
        },
        cursor,
        max_age_ms,
    })
}

fn invalid_params(message: impl Into<String>) -> ErrorData {
    ErrorData::new(ErrorCode::INVALID_PARAMS, message.into(), None)
}

pub fn cancellation_request_id(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let object = value.as_object()?;
    if object.get("jsonrpc").and_then(Value::as_str)? != "2.0" {
        return None;
    }
    if object.get("method").and_then(Value::as_str)? != "notifications/cancelled" {
        return None;
    }
    if object.contains_key("id") {
        return None;
    }
    let params = object.get("params")?.as_object()?;
    let request_id = params.get("requestId")?;
    if !matches!(request_id, Value::Number(_) | Value::String(_)) {
        return None;
    }
    Some(request_key_from_request_id(request_id))
}

pub fn request_key_from_request_id(request_id: &Value) -> String {
    match request_id {
        Value::String(value) => format!("s:{value}"),
        Value::Number(value) => format!("n:{value}"),
        other => format!("j:{other}"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscribeError {
    TooManySubscribers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubscriptionTermination {
    Live,
    Cancelled,
    Terminated,
}

struct EventStreamState {
    filter: SubscriptionFilter,
    request_key: String,
    sender: Option<mpsc::Sender<EventRecord>>,
    truncated: bool,
    terminated: bool,
    cancelled: bool,
    cancel: CancellationToken,
}

#[derive(Clone)]
pub struct EventsHub {
    inner: Arc<EventsHubInner>,
    definitions: EventDefinitions,
}

struct EventsHubInner {
    next_subscription: AtomicU64,
    subscribers: Mutex<HashMap<u64, EventStreamState>>,
}

pub struct EventSubscription {
    id: u64,
    hub: EventsHub,
    receiver: Option<mpsc::Receiver<EventRecord>>,
    cancel: CancellationToken,
}

impl EventsHub {
    pub fn new(definitions: EventDefinitions) -> Self {
        Self {
            inner: Arc::new(EventsHubInner {
                next_subscription: AtomicU64::new(1),
                subscribers: Mutex::new(HashMap::new()),
            }),
            definitions,
        }
    }

    pub fn definitions(&self) -> &EventDefinitions {
        &self.definitions
    }

    pub fn evaluate_events_list(
        &self,
        params: Option<&Value>,
    ) -> Result<CustomResult, ErrorData> {
        parse_events_list_params(params)?;
        Ok(CustomResult(self.definitions.list_result()))
    }

    pub fn subscribe(
        &self,
        request: StreamRequest,
        request_key: String,
    ) -> Result<EventSubscription, SubscribeError> {
        let mut subscribers = self.lock_subscribers();
        if subscribers.len() >= MAX_STREAM_SUBSCRIBERS {
            return Err(SubscribeError::TooManySubscribers);
        }
        let id = self.inner.next_subscription.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel(MAX_EVENTS_PER_SUBSCRIBER);
        let cancel = CancellationToken::new();
        let state = EventStreamState {
            filter: request.filter,
            request_key,
            sender: Some(sender),
            truncated: false,
            terminated: false,
            cancelled: false,
            cancel: cancel.clone(),
        };
        subscribers.insert(id, state);
        drop(subscribers);
        Ok(EventSubscription {
            id,
            hub: self.clone(),
            receiver: Some(receiver),
            cancel,
        })
    }

    pub fn publish(&self, record: EventRecord) -> usize {
        let mut subscribers = self.lock_subscribers();
        let mut delivered = 0;
        for state in subscribers.values_mut() {
            if state.terminated || state.cancelled || !state.filter.matches(&record) {
                continue;
            }
            let sent = state
                .sender
                .as_ref()
                .map(|sender| sender.try_send(record.clone()).is_ok())
                .unwrap_or(false);
            if sent {
                delivered += 1;
            } else {
                overflow_stream(state);
            }
        }
        delivered
    }

    pub fn replay(&self, id: u64, truncated: bool, records: &[EventRecord]) {
        let mut subscribers = self.lock_subscribers();
        let Some(state) = subscribers.get_mut(&id) else {
            return;
        };
        if state.terminated || state.cancelled {
            return;
        }
        state.truncated = state.truncated || truncated;
        for record in records {
            if !state.filter.matches(record) {
                continue;
            }
            let sent = state
                .sender
                .as_ref()
                .map(|sender| sender.try_send(record.clone()).is_ok())
                .unwrap_or(false);
            if !sent {
                overflow_stream(state);
                return;
            }
        }
    }

    pub fn cancel_request(&self, request_key: &str) {
        let mut subscribers = self.lock_subscribers();
        for state in subscribers.values_mut() {
            if state.request_key != request_key || state.terminated || state.cancelled {
                continue;
            }
            state.cancelled = true;
            state.sender = None;
            state.cancel.cancel();
        }
    }

    pub fn shutdown(&self) {
        let mut subscribers = self.lock_subscribers();
        for state in subscribers.values_mut() {
            if state.terminated || state.cancelled {
                continue;
            }
            state.terminated = true;
            state.sender = None;
            state.cancel.cancel();
        }
    }

    #[cfg(test)]
    pub fn subscriber_count(&self) -> usize {
        self.lock_subscribers().len()
    }

    fn lock_subscribers(&self) -> std::sync::MutexGuard<'_, HashMap<u64, EventStreamState>> {
        self.inner
            .subscribers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn overflow_stream(state: &mut EventStreamState) {
    state.truncated = true;
    state.terminated = true;
    state.sender = None;
    state.cancel.cancel();
}

impl EventSubscription {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn take_receiver(&mut self) -> Option<mpsc::Receiver<EventRecord>> {
        self.receiver.take()
    }

    pub fn termination(&self) -> SubscriptionTermination {
        let subscribers = self.hub.lock_subscribers();
        match subscribers.get(&self.id) {
            Some(state) if state.cancelled => SubscriptionTermination::Cancelled,
            Some(state) if state.terminated => SubscriptionTermination::Terminated,
            _ => SubscriptionTermination::Live,
        }
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        let mut subscribers = self.hub.lock_subscribers();
        subscribers.remove(&self.id);
    }
}

pub type ReplayCallback = unsafe extern "C-unwind" fn(
    user_data: *mut c_void,
    request_json: *const c_char,
    out_result_json: *mut *const c_char,
    out_error_message: *mut *const c_char,
) -> c_int;

pub struct CallbackReplayExecutor {
    callback: ReplayCallback,
    user_data: *mut c_void,
    gate: Arc<CallbackGate>,
}

unsafe impl Send for CallbackReplayExecutor {}

unsafe impl Sync for CallbackReplayExecutor {}

impl CallbackReplayExecutor {
    pub fn new(
        callback: ReplayCallback,
        user_data: *mut c_void,
        gate: Arc<CallbackGate>,
    ) -> Self {
        Self {
            callback,
            user_data,
            gate,
        }
    }

    fn execute(&self, request_json: &str) -> Result<String, String> {
        let Some(_guard) = self.gate.enter() else {
            return Err("server is stopping".to_owned());
        };
        let Ok(request_c) = CString::new(request_json) else {
            return Err("event replay request is invalid".to_owned());
        };
        let mut result_pointer: *const c_char = ptr::null();
        let mut error_pointer: *const c_char = ptr::null();
        let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
            (self.callback)(
                self.user_data,
                request_c.as_ptr(),
                &mut result_pointer,
                &mut error_pointer,
            )
        }));
        let status = match outcome {
            Ok(status) => status,
            Err(_) => return Err("event replay callback panicked".to_owned()),
        };
        let error_message = if error_pointer.is_null() {
            None
        } else {
            unsafe { CStr::from_ptr(error_pointer) }
                .to_str()
                .ok()
                .map(str::to_owned)
                .filter(|message| !message.trim().is_empty())
        };
        if status != 0 {
            return Err(
                error_message.unwrap_or_else(|| "event replay callback failed".to_owned())
            );
        }
        if result_pointer.is_null() {
            return Err("event replay callback returned null".to_owned());
        }
        let text = unsafe { CStr::from_ptr(result_pointer) }
            .to_str()
            .map_err(|_| "event replay callback returned non-UTF-8 result".to_owned())?;
        Ok(text.to_owned())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayStatus {
    pub cursor: Option<String>,
    pub truncated: bool,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReplayPage {
    pub events: Vec<EventRecord>,
    pub status: ReplayStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReplayPlan {
    pub events: Vec<EventRecord>,
    pub cursor: Option<String>,
    pub truncated: bool,
}

pub fn parse_replay_page(
    result_json: &str,
    definitions: &EventDefinitions,
    filter: &SubscriptionFilter,
) -> Result<ReplayPage, String> {
    let context = "invalid event replay";
    if result_json.len() > MAX_REPLAY_RESULT_BYTES {
        return Err(format!("{context}: result exceeds maximum size"));
    }
    let value: Value =
        serde_json::from_str(result_json).map_err(|error| format!("{context}: {error}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| format!("{context}: result must be an object"))?;
    for key in object.keys() {
        if !matches!(key.as_str(), "events" | "status") {
            return Err(format!("{context}: result has unknown field '{key}'"));
        }
    }
    let entries = match object.get("events") {
        Some(Value::Array(entries)) => entries,
        Some(_) => return Err(format!("{context}: events must be an array")),
        None => return Err(format!("{context}: missing required field 'events'")),
    };
    if entries.len() > MAX_REPLAY_EVENTS_PER_PAGE {
        return Err(format!("{context}: too many events in page"));
    }
    let mut events = Vec::with_capacity(entries.len());
    let mut event_ids = HashSet::new();
    let mut cursors = HashSet::new();
    for entry in entries {
        let record = parse_record_value(entry, definitions, context)?;
        let encoded = serde_json::to_vec(&record.to_json())
            .map_err(|_| format!("{context}: event cannot be encoded"))?;
        if encoded.len() > MAX_EVENT_RECORD_BYTES {
            return Err(format!("{context}: event exceeds maximum size"));
        }
        if record.name() != filter.name() {
            return Err(format!(
                "{context}: event name does not match the subscription"
            ));
        }
        if !event_ids.insert(record.event_id().to_owned()) {
            return Err(format!("{context}: duplicate eventId"));
        }
        if !cursors.insert(record.cursor().to_owned()) {
            return Err(format!("{context}: duplicate event cursor"));
        }
        events.push(record);
    }
    let status_object = match object.get("status") {
        Some(Value::Object(status)) => status,
        Some(_) => return Err(format!("{context}: status must be an object")),
        None => return Err(format!("{context}: missing required field 'status'")),
    };
    for key in status_object.keys() {
        if !matches!(key.as_str(), "cursor" | "truncated" | "hasMore") {
            return Err(format!("{context}: status has unknown field '{key}'"));
        }
    }
    let cursor = match status_object.get("cursor") {
        Some(Value::Null) => None,
        Some(Value::String(cursor)) => {
            validate_cursor_value(context, cursor)?;
            Some(cursor.clone())
        }
        Some(_) => return Err(format!("{context}: status cursor must be a string or null")),
        None => return Err(format!("{context}: status is missing required field 'cursor'")),
    };
    let truncated = match status_object.get("truncated") {
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(format!("{context}: status truncated must be a boolean")),
        None => {
            return Err(format!(
                "{context}: status is missing required field 'truncated'"
            ));
        }
    };
    let has_more = match status_object.get("hasMore") {
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(format!("{context}: status hasMore must be a boolean")),
        None => return Err(format!("{context}: status is missing required field 'hasMore'")),
    };
    if let Some(last) = events.last() {
        if cursor.as_deref() != Some(last.cursor()) {
            return Err(format!(
                "{context}: status cursor must match the last event cursor"
            ));
        }
    }
    if has_more && cursor.is_none() {
        return Err(format!("{context}: status hasMore requires an active cursor"));
    }
    Ok(ReplayPage {
        events,
        status: ReplayStatus {
            cursor,
            truncated,
            has_more,
        },
    })
}

fn replay_request_json(request: &StreamRequest, cursor: Option<&str>) -> String {
    json!({
        "name": request.filter.name(),
        "arguments": Value::Object(request.filter.arguments().clone()),
        "cursor": cursor,
        "maxAgeMs": request.max_age_ms,
    })
    .to_string()
}

pub fn run_replay(
    replay: Option<&CallbackReplayExecutor>,
    definitions: &EventDefinitions,
    request: &StreamRequest,
) -> Result<ReplayPlan, String> {
    let Some(replay) = replay else {
        return Ok(ReplayPlan {
            events: Vec::new(),
            cursor: None,
            truncated: false,
        });
    };
    let mut events = Vec::new();
    let mut event_ids = HashSet::new();
    let mut event_cursors = HashSet::new();
    let mut page_cursors = HashSet::new();
    let mut cursor = request.cursor.clone();
    let mut truncated = false;
    for _ in 0..MAX_REPLAY_PAGES {
        let request_json = replay_request_json(request, cursor.as_deref());
        let result = replay.execute(&request_json)?;
        let page = parse_replay_page(&result, definitions, &request.filter)?;
        for event in page.events {
            if !event_ids.insert(event.event_id().to_owned()) {
                return Err("invalid event replay: duplicate eventId across pages".to_owned());
            }
            if !event_cursors.insert(event.cursor().to_owned()) {
                return Err("invalid event replay: duplicate event cursor across pages".to_owned());
            }
            events.push(event);
            if events.len() > MAX_REPLAY_EVENTS {
                return Err("invalid event replay: too many events".to_owned());
            }
        }
        truncated = truncated || page.status.truncated;
        if !page.status.has_more {
            return Ok(ReplayPlan {
                events,
                cursor: page.status.cursor,
                truncated,
            });
        }
        let Some(next_cursor) = page.status.cursor else {
            return Err("invalid event replay: status hasMore requires an active cursor".to_owned());
        };
        if Some(next_cursor.as_str()) == cursor.as_deref()
            || !page_cursors.insert(next_cursor.clone())
        {
            return Err("invalid event replay: replay cursor did not advance".to_owned());
        }
        cursor = Some(next_cursor);
    }
    Err("invalid event replay: replay pagination limit exceeded".to_owned())
}

pub fn active_params(
    cursor: Option<&str>,
    truncated: bool,
    heartbeat_ms: u64,
    subscription_id: &Value,
) -> Value {
    json!({
        "cursor": cursor,
        "truncated": truncated,
        "heartbeatMs": heartbeat_ms,
        "_meta": {
            SUBSCRIPTION_ID_META_KEY: subscription_id,
        },
    })
}

pub fn event_params(record: &EventRecord, subscription_id: &Value) -> Value {
    json!({
        "eventId": record.event_id(),
        "name": record.name(),
        "timestamp": record.timestamp(),
        "data": record.data(),
        "cursor": record.cursor(),
        "_meta": {
            SUBSCRIPTION_ID_META_KEY: subscription_id,
        },
    })
}

pub fn heartbeat_params(cursor: Option<&str>, subscription_id: &Value) -> Value {
    json!({
        "cursor": cursor,
        "_meta": {
            SUBSCRIPTION_ID_META_KEY: subscription_id,
        },
    })
}

pub fn terminated_params(subscription_id: &Value) -> Value {
    json!({
        "error": {
            "code": EVENT_TERMINATED_CODE,
            "message": "event stream terminated",
        },
        "_meta": {
            SUBSCRIPTION_ID_META_KEY: subscription_id,
        },
    })
}

pub fn heartbeat_interval(interval: Duration) -> Duration {
    if interval.as_millis() == 0 {
        Duration::from_millis(1)
    } else {
        interval
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_events() -> EventDefinitions {
        let text = json!([
            {
                "name": "light_changed",
                "description": "light state changed",
                "inputSchema": {"type": "object"},
                "payloadSchema": {"type": "object"}
            },
            {
                "name": "job_finished",
                "description": "job finished",
                "delivery": ["push"],
                "inputSchema": {"type": "object"}
            }
        ])
        .to_string();
        parse_events_json(Some(text.as_str())).expect("valid definitions")
    }

    fn record(name: &str, event_id: &str, data: Value) -> EventRecord {
        parse_event_record(
            &json!({
                "eventId": event_id,
                "name": name,
                "timestamp": "2026-12-31T12:00:00.000Z",
                "data": data,
            })
            .to_string(),
            &sample_events(),
        )
        .expect("valid record")
    }

    #[test]
    fn definitions_apply_delivery_default_and_reject_invalid_entries() {
        let definitions = sample_events();
        assert_eq!(definitions.definitions().len(), 2);
        let first = definitions.definitions()[0].to_json();
        assert_eq!(first["delivery"], json!(["push"]));
        assert_eq!(first["payloadSchema"], json!({"type": "object"}));
        let second = definitions.definitions()[1].to_json();
        assert_eq!(second["delivery"], json!(["push"]));
        assert!(second.get("payloadSchema").is_none());
        assert_eq!(
            definitions.extension_value(),
            json!({"events": {"types": ["light_changed", "job_finished"]}})
        );
        assert_eq!(
            definitions.list_result()["resultType"],
            json!("complete")
        );

        let invalid = [
            "{}".to_owned(),
            json!([{"description": "x", "inputSchema": {}}]).to_string(),
            json!([{"name": "a", "inputSchema": {}}]).to_string(),
            json!([{"name": "a", "description": "x"}]).to_string(),
            json!([{"name": "a", "description": "x", "inputSchema": []}]).to_string(),
            json!([{"name": "a", "description": "x", "inputSchema": {}, "payloadSchema": 1}])
                .to_string(),
            json!([{"name": "a", "description": "x", "inputSchema": {}, "extra": true}])
                .to_string(),
            json!([{"name": "a", "description": "x", "delivery": "push", "inputSchema": {}}])
                .to_string(),
            json!([{"name": "a", "description": "x", "delivery": [], "inputSchema": {}}])
                .to_string(),
            json!([{"name": "a", "description": "x", "delivery": ["poll"], "inputSchema": {}}])
                .to_string(),
            json!([{"name": "a", "description": "x", "delivery": ["push", "push"], "inputSchema": {}}])
                .to_string(),
            json!([
                {"name": "a", "description": "x", "inputSchema": {}},
                {"name": "a", "description": "y", "inputSchema": {}}
            ])
            .to_string(),
            json!([{"name": "", "description": "x", "inputSchema": {}}]).to_string(),
            json!([{"name": "a", "description": "", "inputSchema": {}}]).to_string(),
        ];
        for entry in invalid {
            let error = parse_events_json(Some(&entry)).expect_err("invalid definitions");
            assert_eq!(error.status, crate::error::STATUS_CONFIG, "{entry}");
        }
    }

    #[test]
    fn publish_record_validation_applies_cursor_default_and_bounds() {
        let definitions = sample_events();
        let record = parse_event_record(
            &json!({
                "eventId": "evt-1",
                "name": "light_changed",
                "timestamp": "2026-12-31T12:00:00.000Z",
                "data": {"light": "a"}
            })
            .to_string(),
            &definitions,
        )
        .expect("valid record");
        assert_eq!(record.cursor(), "evt-1");
        assert_eq!(record.to_json()["cursor"], json!("evt-1"));

        let explicit = parse_event_record(
            &json!({
                "eventId": "evt-1",
                "name": "light_changed",
                "timestamp": "2026-12-31T12:00:00.000Z",
                "data": {},
                "cursor": "cur-1"
            })
            .to_string(),
            &definitions,
        )
        .expect("valid record");
        assert_eq!(explicit.cursor(), "cur-1");

        let invalid = [
            "not json".to_owned(),
            "[]".to_owned(),
            json!({"eventId": "e", "name": "light_changed", "timestamp": "t"}).to_string(),
            json!({"eventId": "e", "name": "light_changed", "timestamp": "t", "data": []})
                .to_string(),
            json!({"eventId": "e", "name": "light_changed", "timestamp": "t", "data": {}, "x": 1})
                .to_string(),
            json!({"eventId": "e", "name": "unknown", "timestamp": "t", "data": {}}).to_string(),
            json!({"eventId": "", "name": "light_changed", "timestamp": "t", "data": {}})
                .to_string(),
            json!({"eventId": "e", "name": "light_changed", "timestamp": "t", "data": {}, "cursor": 1})
                .to_string(),
            json!({"eventId": "e", "name": "light_changed", "timestamp": "t", "data": {}, "cursor": ""})
                .to_string(),
        ];
        for value in invalid {
            let error = parse_event_record(&value, &definitions).expect_err("invalid record");
            assert_eq!(error.status, crate::error::STATUS_INVALID_ARGUMENT, "{value}");
        }
    }

    #[test]
    fn stream_arguments_match_top_level_data_with_json_equality() {
        let definitions = sample_events();
        let filter = parse_events_stream_params(
            Some(&json!({
                "name": "light_changed",
                "arguments": {"light": "a", "count": 1}
            })),
            &definitions,
        )
        .expect("stream request")
        .filter;
        assert!(filter.matches(&record(
            "light_changed",
            "e1",
            json!({"light": "a", "count": 1.0})
        )));
        assert!(!filter.matches(&record(
            "light_changed",
            "e2",
            json!({"light": "b", "count": 1})
        )));
        assert!(!filter.matches(&record(
            "job_finished",
            "e3",
            json!({"light": "a", "count": 1})
        )));
        let empty = parse_events_stream_params(
            Some(&json!({"name": "light_changed", "arguments": {}})),
            &definitions,
        )
        .expect("empty stream request")
        .filter;
        assert!(empty.matches(&record("light_changed", "e4", json!({"other": true}))));
        let error = parse_events_stream_params(
            Some(&json!({"name": "missing", "arguments": {}})),
            &definitions,
        )
        .expect_err("unknown name");
        assert_eq!(error.code.0, EVENT_NOT_FOUND_CODE);
        let error = parse_events_stream_params(
            Some(&json!({"name": "light_changed", "arguments": {}, "cursor": 1})),
            &definitions,
        )
        .expect_err("bad cursor");
        assert_eq!(error.code.0, ErrorCode::INVALID_PARAMS.0);
        let error = parse_events_stream_params(
            Some(&json!({"name": "light_changed", "arguments": {}, "maxAgeMs": MAX_EVENT_MAX_AGE_MS + 1})),
            &definitions,
        )
        .expect_err("bad maxAgeMs");
        assert_eq!(error.code.0, ErrorCode::INVALID_PARAMS.0);
    }

    #[test]
    fn hub_filters_live_events_and_terminates_overflowing_subscribers() {
        let definitions = sample_events();
        let hub = EventsHub::new(definitions.clone());
        let request = parse_events_stream_params(
            Some(&json!({
                "name": "light_changed",
                "arguments": {"light": "a"}
            })),
            &definitions,
        )
        .expect("stream request");
        let mut subscription = hub
            .subscribe(request, "key-1".to_owned())
            .expect("subscribe");
        let mut receiver = subscription.take_receiver().expect("receiver");
        assert_eq!(hub.publish(record("light_changed", "other", json!({"light": "b"}))), 0);
        assert_eq!(hub.publish(record("light_changed", "match", json!({"light": "a"}))), 1);
        assert_eq!(receiver.try_recv().expect("event").event_id(), "match");
        for index in 0..MAX_EVENTS_PER_SUBSCRIBER {
            let event = record("light_changed", &format!("evt-{index}"), json!({"light": "a"}));
            assert_eq!(hub.publish(event), 1, "event {index}");
        }
        assert_eq!(subscription.termination(), SubscriptionTermination::Live);
        assert_eq!(
            hub.publish(record("light_changed", "overflow", json!({"light": "a"}))),
            0
        );
        assert_eq!(
            subscription.termination(),
            SubscriptionTermination::Terminated
        );
        assert_eq!(hub.subscriber_count(), 1);
        drop(subscription);
        assert_eq!(hub.subscriber_count(), 0);
    }

    #[test]
    fn hub_cancellation_shutdown_and_replay_keep_state_separate() {
        let definitions = sample_events();
        let hub = EventsHub::new(definitions.clone());
        let request = parse_events_stream_params(
            Some(&json!({
                "name": "light_changed",
                "arguments": {"light": "a"}
            })),
            &definitions,
        )
        .expect("stream request");
        let mut first = hub
            .subscribe(request.clone(), "s:11".to_owned())
            .expect("subscribe");
        let mut first_receiver = first.take_receiver().expect("receiver");
        hub.replay(
            first.id(),
            true,
            &[
                record("light_changed", "replayed", json!({"light": "a"})),
                record("light_changed", "filtered", json!({"light": "b"})),
            ],
        );
        assert_eq!(first.termination(), SubscriptionTermination::Live);
        let replayed = first_receiver.try_recv().expect("replayed");
        assert_eq!(replayed.event_id(), "replayed");
        assert!(first_receiver.try_recv().is_err());
        hub.cancel_request("s:11");
        assert_eq!(first.termination(), SubscriptionTermination::Cancelled);
        assert!(first.cancel_token().is_cancelled());
        let mut second = hub
            .subscribe(request, "s:12".to_owned())
            .expect("subscribe");
        hub.shutdown();
        assert_eq!(second.termination(), SubscriptionTermination::Terminated);
        assert_eq!(
            request_key_from_request_id(&json!(11)),
            "n:11"
        );
        assert_ne!(request_key_from_request_id(&json!(11)), request_key_from_request_id(&json!("11")));
        assert_eq!(
            cancellation_request_id(
                json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/cancelled",
                    "params": {"requestId": 11}
                })
                .to_string()
                .as_bytes()
            )
            .as_deref(),
            Some("n:11")
        );
        assert!(cancellation_request_id(
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "notifications/cancelled",
                "params": {"requestId": 11}
            })
            .to_string()
            .as_bytes()
        )
        .is_none());
        second.take_receiver();
    }

    #[test]
    fn replay_without_callback_is_empty() {
        let definitions = sample_events();
        let request = parse_events_stream_params(
            Some(&json!({
                "name": "light_changed",
                "arguments": {"light": "a"},
                "cursor": "requested",
                "maxAgeMs": 1000
            })),
            &definitions,
        )
        .expect("stream request");
        let plan = run_replay(None, &definitions, &request).expect("empty replay");
        assert!(plan.events.is_empty());
        assert_eq!(plan.cursor, None);
        assert!(!plan.truncated);
    }

    #[test]
    fn replay_page_validation_rejects_inconsistent_status_and_records() {
        let definitions = sample_events();
        let filter = SubscriptionFilter {
            name: "light_changed".to_owned(),
            arguments: Map::new(),
        };
        let valid = json!({
            "events": [
                {
                    "eventId": "e1",
                    "name": "light_changed",
                    "timestamp": "2026-12-31T12:00:00.000Z",
                    "data": {"light": "a"},
                    "cursor": "c1"
                }
            ],
            "status": {"cursor": "c1", "truncated": false, "hasMore": false}
        })
        .to_string();
        let page = parse_replay_page(&valid, &definitions, &filter).expect("valid page");
        assert_eq!(page.events.len(), 1);
        assert_eq!(page.status.cursor.as_deref(), Some("c1"));
        assert!(!page.status.truncated);
        assert!(!page.status.has_more);

        let invalid = [
            "not json".to_owned(),
            "{}".to_owned(),
            json!({"events": [], "status": {"cursor": null, "truncated": false}}).to_string(),
            json!({"events": [], "status": {"cursor": 1, "truncated": false, "hasMore": false}}).to_string(),
            json!({"events": [], "status": {"cursor": null, "truncated": "no", "hasMore": false}}).to_string(),
            json!({"events": [], "status": {"cursor": null, "truncated": false, "hasMore": "no"}}).to_string(),
            json!({"events": [], "status": {"cursor": null, "truncated": false, "hasMore": true}}).to_string(),
            json!({
                "events": [{"eventId": "e1", "name": "job_finished", "timestamp": "t", "data": {}}],
                "status": {"cursor": null, "truncated": false, "hasMore": false}
            })
            .to_string(),
            json!({
                "events": [{"eventId": "e1", "name": "light_changed", "timestamp": "t", "data": {}}],
                "status": {"cursor": "different", "truncated": false, "hasMore": false}
            })
            .to_string(),
            json!({
                "events": [
                    {"eventId": "e1", "name": "light_changed", "timestamp": "t", "data": {}, "cursor": "c1"},
                    {"eventId": "e1", "name": "light_changed", "timestamp": "t", "data": {}, "cursor": "c2"}
                ],
                "status": {"cursor": "c2", "truncated": false, "hasMore": false}
            })
            .to_string(),
            json!({
                "events": [],
                "status": {"cursor": null, "truncated": false, "hasMore": false},
                "extra": true
            })
            .to_string(),
        ];
        for value in invalid {
            let error = parse_replay_page(&value, &definitions, &filter).expect_err("invalid page");
            assert!(error.contains("invalid event replay"), "{error}");
        }
    }
}
