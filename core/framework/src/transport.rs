use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_void};
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::cancel::CancellationToken;
use crate::config::{DEFAULT_CONNECT_TIMEOUT_MS, DEFAULT_READ_TIMEOUT_MS, EndpointConfig};
use crate::error::{
    AgentError, TransportKind, redact_excerpt, redact_secrets, strip_url_userinfo,
};
use crate::observer::Observer;
use crate::sse::StreamAssembler;
use crate::types::TurnOutcome;
use crate::wire::ChatRequestSpec;

pub const DEFAULT_BODY_EXCERPT_BYTES: usize = 4_096;
const DEFAULT_MAX_BODY_BYTES: usize = 1_048_576;
const MAX_RESPONSE_HEADER_BYTES: usize = 65_536;
const REDACTION_LOOKAHEAD_BYTES: usize = 4_096;
const CURL_ERROR_SIZE: usize = 256;
const TRUNCATION_MARKER: &str = "…<truncated>";

const CURLOPT_WRITEDATA: c_int = 10001;
const CURLOPT_URL: c_int = 10002;
const CURLOPT_ERRORBUFFER: c_int = 10010;
const CURLOPT_POSTFIELDS: c_int = 10015;
const CURLOPT_LOW_SPEED_LIMIT: c_int = 19;
const CURLOPT_LOW_SPEED_TIME: c_int = 20;
const CURLOPT_WRITEFUNCTION: c_int = 20011;
const CURLOPT_HTTPHEADER: c_int = 10023;
const CURLOPT_HEADERDATA: c_int = 10029;
const CURLOPT_NOPROGRESS: c_int = 43;
const CURLOPT_POST: c_int = 47;
const CURLOPT_FOLLOWLOCATION: c_int = 52;
const CURLOPT_XFERINFODATA: c_int = 10057;
const CURLOPT_POSTFIELDSIZE: c_int = 60;
const CURLOPT_SSL_VERIFYPEER: c_int = 64;
const CURLOPT_CAINFO: c_int = 10065;
const CURLOPT_HEADERFUNCTION: c_int = 20079;
const CURLOPT_SSL_VERIFYHOST: c_int = 81;
const CURLOPT_NOSIGNAL: c_int = 99;
const CURLOPT_ACCEPT_ENCODING: c_int = 10102;
const CURLOPT_CONNECTTIMEOUT_MS: c_int = 156;
const CURLOPT_XFERINFOFUNCTION: c_int = 20219;
const CURLOPT_PROTOCOLS_STR: c_int = 10318;
const CURLINFO_RESPONSE_CODE: c_int = 0x200002;

const CURL_GLOBAL_DEFAULT: c_long = 3;
const CURLOPT_LONG_MAX: u64 = c_long::MAX as u64;
const CURLM_OK: c_int = 0;
const CURLM_CALL_MULTI_PERFORM: c_int = -1;
const CURLMSG_DONE: c_int = 1;
const MULTI_POLL_INTERVAL_MS: c_int = 50;

type Curl = c_void;
type CurlMulti = c_void;
type CurlSlist = c_void;

#[repr(C)]
struct CurlMsg {
    msg: c_int,
    easy_handle: *mut Curl,
    data: CurlMsgData,
}

#[repr(C)]
union CurlMsgData {
    whatever: *mut c_void,
    result: c_int,
}

unsafe extern "C" {
    fn curl_global_init(flags: c_long) -> c_int;
    fn curl_easy_init() -> *mut Curl;
    fn curl_easy_cleanup(handle: *mut Curl);
    fn curl_easy_setopt(handle: *mut Curl, option: c_int, ...) -> c_int;
    fn curl_easy_getinfo(handle: *mut Curl, info: c_int, ...) -> c_int;
    fn curl_easy_strerror(code: c_int) -> *const c_char;
    fn curl_multi_init() -> *mut CurlMulti;
    fn curl_multi_cleanup(handle: *mut CurlMulti) -> c_int;
    fn curl_multi_add_handle(handle: *mut CurlMulti, easy: *mut Curl) -> c_int;
    fn curl_multi_remove_handle(handle: *mut CurlMulti, easy: *mut Curl) -> c_int;
    fn curl_multi_perform(handle: *mut CurlMulti, running_handles: *mut c_int) -> c_int;
    fn curl_multi_poll(
        handle: *mut CurlMulti,
        extra_fds: *mut c_void,
        extra_nfds: c_uint,
        timeout_ms: c_int,
        numfds: *mut c_int,
    ) -> c_int;
    fn curl_multi_info_read(handle: *mut CurlMulti, msgs_in_queue: *mut c_int) -> *mut CurlMsg;
    fn curl_multi_strerror(code: c_int) -> *const c_char;
    fn curl_slist_append(list: *mut CurlSlist, value: *const c_char) -> *mut CurlSlist;
    fn curl_slist_free_all(list: *mut CurlSlist);
}

static CURL_INIT: OnceLock<Result<(), String>> = OnceLock::new();

fn ensure_global_init() -> Result<(), AgentError> {
    let result = CURL_INIT.get_or_init(|| {
        let code = unsafe { curl_global_init(CURL_GLOBAL_DEFAULT) };
        if code == 0 {
            Ok(())
        } else {
            Err(format!(
                "curl_global_init failed ({code}): {}",
                curl_error_text(code)
            ))
        }
    });
    match result {
        Ok(()) => Ok(()),
        Err(message) => Err(AgentError::transport(
            TransportKind::Other,
            strip_url_userinfo(message),
        )),
    }
}

#[derive(Clone)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub connect_timeout_ms: u64,
    pub read_timeout_ms: u64,
    pub max_body_bytes: usize,
    pub cancellation: Option<CancellationToken>,
}

impl HttpRequest {
    pub fn post(url: impl Into<String>, body: impl Into<Vec<u8>>) -> Self {
        Self {
            url: url.into(),
            headers: Vec::new(),
            body: body.into(),
            connect_timeout_ms: DEFAULT_CONNECT_TIMEOUT_MS,
            read_timeout_ms: DEFAULT_READ_TIMEOUT_MS,
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            cancellation: None,
        }
    }
}

impl fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, _)| (name.as_str(), "<redacted>"))
            .collect();
        let safe_url = strip_url_userinfo(&self.url);
        formatter
            .debug_struct("HttpRequest")
            .field("url", &safe_url)
            .field("headers", &headers)
            .field("body", &"<redacted>")
            .field("connect_timeout_ms", &self.connect_timeout_ms)
            .field("read_timeout_ms", &self.read_timeout_ms)
            .field("max_body_bytes", &self.max_body_bytes)
            .field("cancellation", &self.cancellation.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub truncated: bool,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct HttpClient;

impl HttpClient {
    pub fn new() -> Result<Self, AgentError> {
        ensure_global_init()?;
        Ok(Self)
    }

    pub fn send(&self, request: &HttpRequest) -> Result<HttpResponse, AgentError> {
        self.execute(request, None)
    }

    pub fn stream(
        &self,
        request: &HttpRequest,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), AgentError>,
    ) -> Result<HttpResponse, AgentError> {
        self.execute(request, Some(on_chunk))
    }

    pub fn stream_chat(
        &self,
        spec: &ChatRequestSpec,
        endpoint: &EndpointConfig,
        cancellation: &CancellationToken,
        observer: &mut dyn Observer,
    ) -> Result<TurnOutcome, AgentError> {
        if cancellation.is_cancelled() {
            return Err(AgentError::cancelled());
        }
        endpoint.validate()?;
        validate_url(&spec.url)?;
        validate_headers(&spec.headers)?;
        let body = serde_json::to_vec(&spec.body)
            .map_err(|error| AgentError::config(format!("failed to encode request body: {error}")))?;
        let secrets = collect_secrets(spec, endpoint);
        let secret_refs: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let max_secret_len = secrets.iter().map(String::len).max().unwrap_or(0);
        let max_capture = DEFAULT_BODY_EXCERPT_BYTES
            .saturating_add(max_secret_len)
            .saturating_add(REDACTION_LOOKAHEAD_BYTES);
        let request = HttpRequest {
            url: spec.url.clone(),
            headers: spec.headers.clone(),
            body,
            connect_timeout_ms: endpoint.connect_timeout_ms,
            read_timeout_ms: endpoint.read_timeout_ms,
            max_body_bytes: max_capture,
            cancellation: Some(cancellation.clone()),
        };
        let mut assembler = StreamAssembler::new();
        let stream_result = {
            let mut on_chunk = |chunk: &[u8]| -> Result<(), AgentError> {
                if cancellation.is_cancelled() {
                    return Err(AgentError::cancelled());
                }
                assembler.feed_bytes(chunk, &mut *observer)?;
                if cancellation.is_cancelled() {
                    return Err(AgentError::cancelled());
                }
                Ok(())
            };
            self.stream(&request, &mut on_chunk)
        };
        let response = match stream_result {
            Ok(response) => response,
            Err(error) => {
                return Err(map_stream_error(error, &secret_refs, cancellation));
            }
        };
        if !(200..=299).contains(&response.status) {
            return Err(http_error(&response, &secret_refs));
        }
        assembler
            .finish()
            .map_err(|error| sanitize_agent_error(error, &secret_refs))
    }

    fn execute(
        &self,
        request: &HttpRequest,
        on_chunk: Option<&mut dyn FnMut(&[u8]) -> Result<(), AgentError>>,
    ) -> Result<HttpResponse, AgentError> {
        ensure_global_init()?;
        validate_request(request)?;
        if request
            .cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AgentError::cancelled());
        }
        let url = CString::new(request.url.as_str())
            .map_err(|_| AgentError::config("request URL contains a NUL byte"))?;
        let protocols = CString::new("http,https")
            .map_err(|_| AgentError::transport(TransportKind::Other, "invalid protocols value"))?;
        let accept_encoding = CString::new("")
            .map_err(|_| AgentError::transport(TransportKind::Other, "invalid accept-encoding value"))?;
        let ca_bundle = ca_bundle_path().and_then(|path| CString::new(path).ok());
        let body_size = c_long::try_from(request.body.len())
            .map_err(|_| AgentError::config("request body is too large"))?;
        let read_timeout = Duration::from_millis(request.read_timeout_ms);

        let handle = EasyHandle::new()?;
        let mut error_buffer = [0u8; CURL_ERROR_SIZE];
        let mut header_list = HeaderList::new();
        for (name, value) in &request.headers {
            header_list.append(name, value)?;
        }
        let mut stream_slot = on_chunk;
        let stream = if let Some(callback) = stream_slot.as_mut() {
            Some(StreamSink {
                data: ptr::from_mut(callback).cast(),
                call: call_stream_sink,
            })
        } else {
            None
        };
        let mut context = CallbackContext {
            headers_raw: Vec::new(),
            header_line: Vec::new(),
            header_overflow: false,
            status: None,
            body: Vec::new(),
            max_body_bytes: request.max_body_bytes,
            body_truncated: false,
            stream,
            callback_error: None,
            cancellation: request.cancellation.clone(),
            timed_out: false,
            last_activity: Instant::now(),
            last_dlnow: -1,
            last_ulnow: -1,
            read_timeout,
        };
        let context_ptr = ptr::from_mut(&mut context).cast::<c_void>();

        unsafe {
            set_ptr(handle.ptr, CURLOPT_URL, url.as_ptr().cast())?;
            set_ptr(
                handle.ptr,
                CURLOPT_ERRORBUFFER,
                error_buffer.as_mut_ptr().cast(),
            )?;
            set_ptr(
                handle.ptr,
                CURLOPT_ACCEPT_ENCODING,
                accept_encoding.as_ptr().cast(),
            )?;
            set_ptr(
                handle.ptr,
                CURLOPT_PROTOCOLS_STR,
                protocols.as_ptr().cast(),
            )?;
            set_long(handle.ptr, CURLOPT_NOSIGNAL, 1)?;
            set_long(handle.ptr, CURLOPT_SSL_VERIFYPEER, 1)?;
            set_long(handle.ptr, CURLOPT_SSL_VERIFYHOST, 2)?;
            if let Some(path) = ca_bundle.as_ref() {
                set_ptr(handle.ptr, CURLOPT_CAINFO, path.as_ptr().cast())?;
            }
            set_long(handle.ptr, CURLOPT_FOLLOWLOCATION, 0)?;
            set_long(handle.ptr, CURLOPT_POST, 1)?;
            set_ptr(handle.ptr, CURLOPT_POSTFIELDS, request.body.as_ptr().cast())?;
            set_long(handle.ptr, CURLOPT_POSTFIELDSIZE, body_size)?;
            set_ptr(
                handle.ptr,
                CURLOPT_WRITEFUNCTION,
                write_callback as *const c_void,
            )?;
            set_ptr(handle.ptr, CURLOPT_WRITEDATA, context_ptr)?;
            set_ptr(
                handle.ptr,
                CURLOPT_HEADERFUNCTION,
                header_callback as *const c_void,
            )?;
            set_ptr(handle.ptr, CURLOPT_HEADERDATA, context_ptr)?;
            if !header_list.is_empty() {
                set_ptr(handle.ptr, CURLOPT_HTTPHEADER, header_list.raw())?;
            }
            set_long(
                handle.ptr,
                CURLOPT_CONNECTTIMEOUT_MS,
                clamp_timeout(request.connect_timeout_ms),
            )?;
            let low_speed_seconds = request.read_timeout_ms.div_ceil(1000).max(1);
            set_long(
                handle.ptr,
                CURLOPT_LOW_SPEED_TIME,
                clamp_timeout(low_speed_seconds),
            )?;
            set_long(handle.ptr, CURLOPT_LOW_SPEED_LIMIT, 1)?;
            set_long(handle.ptr, CURLOPT_NOPROGRESS, 0)?;
            set_ptr(
                handle.ptr,
                CURLOPT_XFERINFOFUNCTION,
                progress_callback as *const c_void,
            )?;
            set_ptr(handle.ptr, CURLOPT_XFERINFODATA, context_ptr)?;
        }

        let multi = MultiHandle::new(handle.ptr)?;
        let mut running: c_int = 0;
        let mut completion_code: Option<c_int> = None;
        let mut multi_failure: Option<AgentError> = None;
        loop {
            if context
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                break;
            }
            let perform_code = unsafe { curl_multi_perform(multi.ptr, &mut running) };
            if perform_code == CURLM_CALL_MULTI_PERFORM {
                continue;
            }
            if perform_code != CURLM_OK {
                multi_failure = Some(multi_error("curl_multi_perform", perform_code));
                break;
            }
            if running == 0 {
                let mut queue: c_int = 0;
                loop {
                    let message = unsafe { curl_multi_info_read(multi.ptr, &mut queue) };
                    if message.is_null() {
                        break;
                    }
                    let message = unsafe { &*message };
                    if message.msg == CURLMSG_DONE && message.easy_handle == handle.ptr {
                        completion_code = Some(unsafe { message.data.result });
                        break;
                    }
                }
                if completion_code.is_none() {
                    multi_failure = Some(AgentError::transport(
                        TransportKind::Other,
                        "curl multi completed without a transfer result",
                    ));
                }
                break;
            }
            if context.timed_out {
                break;
            }
            if context
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                break;
            }
            if context.last_activity.elapsed() >= context.read_timeout {
                context.timed_out = true;
                break;
            }
            let mut ready: c_int = 0;
            let poll_code = unsafe {
                curl_multi_poll(
                    multi.ptr,
                    ptr::null_mut(),
                    0,
                    MULTI_POLL_INTERVAL_MS,
                    &mut ready,
                )
            };
            if poll_code == CURLM_CALL_MULTI_PERFORM {
                continue;
            }
            if poll_code != CURLM_OK {
                multi_failure = Some(multi_error("curl_multi_poll", poll_code));
                break;
            }
        }
        drop(multi);
        let perform_code = completion_code.unwrap_or(0);

        if context
            .cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AgentError::cancelled());
        }
        if let Some(error) = context.callback_error {
            return Err(error);
        }
        if context.header_overflow {
            return Err(AgentError::protocol(format!(
                "response headers exceeded {MAX_RESPONSE_HEADER_BYTES} bytes"
            )));
        }
        if context.timed_out {
            return Err(AgentError::transport(
                TransportKind::Timeout,
                format!(
                    "request to {} timed out after {} ms without activity",
                    strip_url_userinfo(&request.url),
                    request.read_timeout_ms
                ),
            ));
        }
        if let Some(error) = multi_failure {
            return Err(error);
        }
        if perform_code != 0 {
            return Err(classify_perform_error(
                perform_code,
                &error_buffer,
                &request.url,
            ));
        }

        let mut status_code: c_long = 0;
        let info_code = unsafe {
            curl_easy_getinfo(
                handle.ptr,
                CURLINFO_RESPONSE_CODE,
                &mut status_code as *mut c_long,
            )
        };
        if info_code != 0 {
            return Err(AgentError::transport(
                TransportKind::Other,
                format!(
                    "curl_easy_getinfo failed ({info_code}): {}",
                    curl_error_text(info_code)
                ),
            ));
        }
        let status = u16::try_from(status_code).map_err(|_| {
            AgentError::transport(
                TransportKind::Other,
                "response status code is out of range",
            )
        })?;
        Ok(HttpResponse {
            status,
            headers: parse_headers(&context.headers_raw),
            body: context.body,
            truncated: context.body_truncated,
        })
    }
}

fn validate_request(request: &HttpRequest) -> Result<(), AgentError> {
    validate_url(&request.url)?;
    validate_headers(&request.headers)?;
    if request.connect_timeout_ms == 0 {
        return Err(AgentError::config(
            "request connect_timeout_ms must be greater than zero",
        ));
    }
    if request.read_timeout_ms == 0 {
        return Err(AgentError::config(
            "request read_timeout_ms must be greater than zero",
        ));
    }
    Ok(())
}

fn validate_url(url: &str) -> Result<(), AgentError> {
    if url.is_empty() {
        return Err(AgentError::config("request URL must not be empty"));
    }
    if url
        .chars()
        .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(AgentError::config(
            "request URL must not contain whitespace or control characters",
        ));
    }
    let Some(separator) = url.find("://") else {
        return Err(AgentError::config("request URL must be absolute"));
    };
    let scheme = url[..separator].to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return Err(AgentError::config("request URL must use http or https"));
    }
    let rest = &url[separator + 3..];
    let authority_end = rest
        .find(|character| character == '/' || character == '?' || character == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return Err(AgentError::config("request URL must include a host"));
    }
    if authority.contains('@') {
        return Err(AgentError::config("request URL must not contain userinfo"));
    }
    Ok(())
}

fn validate_headers(headers: &[(String, String)]) -> Result<(), AgentError> {
    for (name, value) in headers {
        if name.is_empty() || !name.bytes().all(is_header_name_byte) {
            return Err(AgentError::config("request header name is invalid"));
        }
        if value
            .bytes()
            .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
        {
            return Err(AgentError::config("request header value is invalid"));
        }
    }
    Ok(())
}

fn is_header_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn collect_secrets(spec: &ChatRequestSpec, endpoint: &EndpointConfig) -> Vec<String> {
    let mut secrets = Vec::new();
    push_secret(&mut secrets, &endpoint.api_token);
    for (_, value) in &endpoint.extra_headers {
        push_secret(&mut secrets, value);
    }
    for (name, value) in &spec.headers {
        if name.eq_ignore_ascii_case("authorization") {
            if let Some(token) = bearer_token(value) {
                push_secret(&mut secrets, token);
            }
        }
        if !is_non_secret_header(name) {
            push_secret(&mut secrets, value);
        }
    }
    secrets
}

fn push_secret(secrets: &mut Vec<String>, value: &str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() && !secrets.iter().any(|existing| existing == trimmed) {
        secrets.push(trimmed.to_owned());
    }
}

fn bearer_token(value: &str) -> Option<&str> {
    let (scheme, token) = value.trim().split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    if token.is_empty() { None } else { Some(token) }
}

fn is_non_secret_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("content-type")
        || name.eq_ignore_ascii_case("user-agent")
        || name.eq_ignore_ascii_case("accept")
        || name.eq_ignore_ascii_case("accept-encoding")
        || name.eq_ignore_ascii_case("content-length")
}

fn map_stream_error(
    error: AgentError,
    secrets: &[&str],
    cancellation: &CancellationToken,
) -> AgentError {
    if cancellation.is_cancelled() || error.is_cancelled() {
        return AgentError::cancelled();
    }
    sanitize_agent_error(error, secrets)
}

fn sanitize_agent_error(error: AgentError, secrets: &[&str]) -> AgentError {
    match error {
        AgentError::Config { message } => AgentError::config(sanitize(&message, secrets)),
        AgentError::Transport { kind, message } => {
            AgentError::transport(kind, sanitize(&message, secrets))
        }
        AgentError::Http {
            status,
            retry_after,
            retry_after_ms,
            log_id,
            body_excerpt,
            ..
        } => AgentError::http(
            status,
            retry_after.map(|value| sanitize(&value, secrets)),
            retry_after_ms.map(|value| sanitize(&value, secrets)),
            log_id.map(|value| sanitize(&value, secrets)),
            body_excerpt.map(|value| sanitize(&value, secrets)),
        ),
        AgentError::Protocol { message } => AgentError::protocol(sanitize(&message, secrets)),
        AgentError::Context { message } => AgentError::context(sanitize(&message, secrets)),
        AgentError::ExternalMessage { message } => {
            AgentError::external_message(sanitize(&message, secrets))
        }
        AgentError::Acknowledge { message } => {
            AgentError::acknowledge(sanitize(&message, secrets))
        }
        AgentError::Cancelled => AgentError::cancelled(),
    }
}

fn sanitize(text: &str, secrets: &[&str]) -> String {
    strip_url_userinfo(&redact_secrets(text, secrets))
}

fn http_error(response: &HttpResponse, secrets: &[&str]) -> AgentError {
    let excerpt = if response.body.is_empty() {
        None
    } else {
        let mut text = redact_excerpt(&response.body, secrets, DEFAULT_BODY_EXCERPT_BYTES);
        if response.truncated && !text.ends_with(TRUNCATION_MARKER) {
            text.push_str(TRUNCATION_MARKER);
        }
        Some(text)
    };
    let retry_after = response
        .header("retry-after")
        .map(|value| sanitize(value, secrets));
    let retry_after_ms = response
        .header("retry-after-ms")
        .map(|value| sanitize(value, secrets));
    let log_id = response
        .header("x-opencode-log-id")
        .map(|value| sanitize(value, secrets));
    AgentError::http(
        response.status,
        retry_after,
        retry_after_ms,
        log_id,
        excerpt,
    )
}

struct MultiHandle {
    ptr: *mut CurlMulti,
    easy: *mut Curl,
    attached: bool,
}

impl MultiHandle {
    fn new(easy: *mut Curl) -> Result<Self, AgentError> {
        let ptr = unsafe { curl_multi_init() };
        if ptr.is_null() {
            return Err(AgentError::transport(
                TransportKind::Other,
                "curl_multi_init failed",
            ));
        }
        let code = unsafe { curl_multi_add_handle(ptr, easy) };
        if code != CURLM_OK {
            unsafe { curl_multi_cleanup(ptr) };
            return Err(multi_error("curl_multi_add_handle", code));
        }
        Ok(Self {
            ptr,
            easy,
            attached: true,
        })
    }

    fn detach(&mut self) {
        if self.attached {
            self.attached = false;
            unsafe { curl_multi_remove_handle(self.ptr, self.easy) };
        }
    }
}

impl Drop for MultiHandle {
    fn drop(&mut self) {
        self.detach();
        unsafe { curl_multi_cleanup(self.ptr) };
    }
}

fn multi_error(operation: &str, code: c_int) -> AgentError {
    let message = unsafe { curl_multi_strerror(code) };
    let reason = if message.is_null() {
        format!("curl multi error {code}")
    } else {
        unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned()
    };
    AgentError::transport(
        TransportKind::Other,
        format!("{operation} failed ({code}): {reason}"),
    )
}

struct EasyHandle {
    ptr: *mut Curl,
}

impl EasyHandle {
    fn new() -> Result<Self, AgentError> {
        let ptr = unsafe { curl_easy_init() };
        if ptr.is_null() {
            return Err(AgentError::transport(
                TransportKind::Other,
                "curl_easy_init failed",
            ));
        }
        Ok(Self { ptr })
    }
}

impl Drop for EasyHandle {
    fn drop(&mut self) {
        unsafe { curl_easy_cleanup(self.ptr) };
    }
}

struct HeaderList {
    head: *mut CurlSlist,
}

impl HeaderList {
    fn new() -> Self {
        Self {
            head: ptr::null_mut(),
        }
    }

    fn is_empty(&self) -> bool {
        self.head.is_null()
    }

    fn raw(&self) -> *mut c_void {
        self.head.cast()
    }

    fn append(&mut self, name: &str, value: &str) -> Result<(), AgentError> {
        let line = CString::new(format!("{name}: {value}"))
            .map_err(|_| AgentError::config("request header is invalid"))?;
        let next = unsafe { curl_slist_append(self.head, line.as_ptr()) };
        if next.is_null() {
            return Err(AgentError::transport(
                TransportKind::Other,
                "curl_slist_append failed",
            ));
        }
        self.head = next;
        Ok(())
    }
}

impl Drop for HeaderList {
    fn drop(&mut self) {
        if !self.head.is_null() {
            unsafe { curl_slist_free_all(self.head) };
        }
    }
}

#[derive(Clone, Copy)]
struct StreamSink {
    data: *mut c_void,
    call: unsafe fn(*mut c_void, &[u8]) -> Result<(), AgentError>,
}

struct CallbackContext {
    headers_raw: Vec<u8>,
    header_line: Vec<u8>,
    header_overflow: bool,
    status: Option<u16>,
    body: Vec<u8>,
    max_body_bytes: usize,
    body_truncated: bool,
    stream: Option<StreamSink>,
    callback_error: Option<AgentError>,
    cancellation: Option<CancellationToken>,
    timed_out: bool,
    last_activity: Instant,
    last_dlnow: i64,
    last_ulnow: i64,
    read_timeout: Duration,
}

impl CallbackContext {
    fn capture_body(&mut self, chunk: &[u8]) {
        if self.body.len() >= self.max_body_bytes {
            self.body_truncated = true;
            return;
        }
        let remaining = self.max_body_bytes - self.body.len();
        if chunk.len() > remaining {
            self.body.extend_from_slice(&chunk[..remaining]);
            self.body_truncated = true;
        } else {
            self.body.extend_from_slice(chunk);
        }
    }
}

unsafe fn call_stream_sink(data: *mut c_void, chunk: &[u8]) -> Result<(), AgentError> {
    let slot = unsafe { &mut *(data as *mut &mut dyn FnMut(&[u8]) -> Result<(), AgentError>) };
    let callback = &mut **slot;
    catch_unwind(AssertUnwindSafe(|| callback(chunk))).unwrap_or_else(|_| {
        Err(AgentError::transport(
            TransportKind::Other,
            "stream callback panicked",
        ))
    })
}

unsafe extern "C" fn header_callback(
    buffer: *mut c_char,
    size: usize,
    nitems: usize,
    userdata: *mut c_void,
) -> usize {
    let Some(total) = size.checked_mul(nitems) else {
        return 0;
    };
    if total == 0 {
        return 0;
    }
    if buffer.is_null() || userdata.is_null() {
        return 0;
    }
    let context = unsafe { &mut *(userdata as *mut CallbackContext) };
    context.last_activity = Instant::now();
    if context.headers_raw.len().saturating_add(total) > MAX_RESPONSE_HEADER_BYTES {
        context.header_overflow = true;
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(buffer as *const u8, total) };
    context.headers_raw.extend_from_slice(bytes);
    for &byte in bytes {
        if byte == b'\n' {
            let line = std::mem::take(&mut context.header_line);
            let line = line.strip_suffix(b"\r").unwrap_or(&line);
            if let Some(status) = parse_status_line(line) {
                context.status = Some(status);
            }
        } else {
            context.header_line.push(byte);
        }
    }
    total
}

unsafe extern "C" fn write_callback(
    buffer: *mut c_char,
    size: usize,
    nitems: usize,
    userdata: *mut c_void,
) -> usize {
    let Some(total) = size.checked_mul(nitems) else {
        return 0;
    };
    if total == 0 {
        return 0;
    }
    if buffer.is_null() || userdata.is_null() {
        return 0;
    }
    let context = unsafe { &mut *(userdata as *mut CallbackContext) };
    context.last_activity = Instant::now();
    if context
        .cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return 0;
    }
    let chunk = unsafe { std::slice::from_raw_parts(buffer as *const u8, total) };
    context.capture_body(chunk);
    if matches!(context.status, Some(200..=299)) {
        if let Some(stream) = context.stream {
            let result = unsafe { (stream.call)(stream.data, chunk) };
            if let Err(error) = result {
                context.callback_error = Some(error);
                return 0;
            }
            if context
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
            {
                return 0;
            }
        }
    }
    total
}

unsafe extern "C" fn progress_callback(
    userdata: *mut c_void,
    _dltotal: i64,
    dlnow: i64,
    _ultotal: i64,
    ulnow: i64,
) -> c_int {
    if userdata.is_null() {
        return 0;
    }
    let context = unsafe { &mut *(userdata as *mut CallbackContext) };
    if let Some(token) = &context.cancellation {
        if token.is_cancelled() {
            return 1;
        }
    }
    if dlnow != context.last_dlnow || ulnow != context.last_ulnow {
        context.last_dlnow = dlnow;
        context.last_ulnow = ulnow;
        context.last_activity = Instant::now();
    }
    if context.last_activity.elapsed() >= context.read_timeout {
        context.timed_out = true;
        return 1;
    }
    0
}

fn parse_status_line(line: &[u8]) -> Option<u16> {
    let text = std::str::from_utf8(line).ok()?;
    let rest = text.strip_prefix("HTTP/")?;
    let (_, code) = rest.split_once(' ')?;
    code.split_whitespace().next()?.parse::<u16>().ok()
}

unsafe fn set_long(handle: *mut Curl, option: c_int, value: c_long) -> Result<(), AgentError> {
    let code = unsafe { curl_easy_setopt(handle, option, value) };
    check_setopt(code, option)
}

unsafe fn set_ptr(
    handle: *mut Curl,
    option: c_int,
    value: *const c_void,
) -> Result<(), AgentError> {
    let code = unsafe { curl_easy_setopt(handle, option, value) };
    check_setopt(code, option)
}

fn check_setopt(code: c_int, option: c_int) -> Result<(), AgentError> {
    if code == 0 {
        Ok(())
    } else {
        Err(AgentError::transport(
            TransportKind::Other,
            format!(
                "curl_easy_setopt({option}) failed ({code}): {}",
                curl_error_text(code)
            ),
        ))
    }
}

fn clamp_timeout(timeout_ms: u64) -> c_long {
    timeout_ms.min(CURLOPT_LONG_MAX) as c_long
}

fn ca_bundle_path() -> Option<&'static str> {
    ["/etc/ssl/certs/ca-certificates.crt", "/etc/ssl/cert.pem"]
        .into_iter()
        .find(|path| std::path::Path::new(path).is_file())
}

fn curl_error_text(code: c_int) -> String {
    let message = unsafe { curl_easy_strerror(code) };
    if message.is_null() {
        return format!("curl error {code}");
    }
    unsafe { CStr::from_ptr(message) }
        .to_string_lossy()
        .into_owned()
}

fn classify_perform_error(
    code: c_int,
    error_buffer: &[u8; CURL_ERROR_SIZE],
    url: &str,
) -> AgentError {
    let kind = classify_curl_code(code);
    let reason = error_buffer_message(error_buffer).unwrap_or_else(|| curl_error_text(code));
    AgentError::transport(
        kind,
        format!("request to {} failed: {reason}", strip_url_userinfo(url)),
    )
}

fn error_buffer_message(buffer: &[u8; CURL_ERROR_SIZE]) -> Option<String> {
    let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    if end == 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&buffer[..end]).trim().to_owned();
    if text.is_empty() { None } else { Some(text) }
}

fn classify_curl_code(code: c_int) -> TransportKind {
    match code {
        28 => TransportKind::Timeout,
        42 => TransportKind::Aborted,
        5 | 6 => TransportKind::Dns,
        7 => TransportKind::Connect,
        18 | 52 | 55 | 56 => TransportKind::Reset,
        35 | 53 | 54 | 58 | 59 | 60 | 64 | 66 | 77 | 80 | 82 | 83 | 90 | 91 | 98 => {
            TransportKind::Tls
        }
        _ => TransportKind::Other,
    }
}

fn parse_headers(raw: &[u8]) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in raw.split(|byte| *byte == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if line.starts_with(b"HTTP/") {
            headers.clear();
            continue;
        }
        if line[0] == b' ' || line[0] == b'\t' {
            if let Some((_, value)) = headers.last_mut() {
                let continuation = String::from_utf8_lossy(line).trim().to_owned();
                if !continuation.is_empty() {
                    if !value.is_empty() {
                        value.push(' ');
                    }
                    value.push_str(&continuation);
                }
            }
            continue;
        }
        let Some(colon) = line.iter().position(|byte| *byte == b':') else {
            continue;
        };
        let name = String::from_utf8_lossy(&line[..colon]).trim().to_owned();
        let value = String::from_utf8_lossy(&line[colon + 1..])
            .trim()
            .to_owned();
        if !name.is_empty() {
            headers.push((name, value));
        }
    }
    headers
}
