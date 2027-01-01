use std::borrow::Cow;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rmcp::RoleServer;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, CustomNotification,
    CustomRequest, CustomResult, ErrorCode, ErrorData, Implementation, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig as McpServerConfig,
    ServerNotification, Tool,
};
use rmcp::service::{Peer, RequestContext};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::ServerHandler;
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use tower_service::Service;

use crate::advertisement::{Advertisement, Advertiser, MdnsAdvertiser, ServiceRecord};
use crate::error::ApiError;
use crate::events::{
    CallbackReplayExecutor, EVENT_CANCELLED_CODE, EVENTS_ACTIVE_METHOD, EVENTS_EVENT_METHOD,
    EVENTS_EXTENSION, EVENTS_HEARTBEAT_METHOD, EVENTS_LIST_METHOD, EVENTS_STREAM_METHOD,
    EVENTS_TERMINATED_METHOD, EventRecord, EventsHub, HEARTBEAT_INTERVAL_MS, StreamRequest,
    SubscribeError, SubscriptionTermination, TOO_MANY_SUBSCRIBERS_CODE, active_params,
    cancellation_request_id, event_params, heartbeat_interval, heartbeat_params,
    parse_events_stream_params, request_key_from_request_id, run_replay, terminated_params,
};
use crate::options::ServerConfig;
use crate::tools::{CallbackGate, CallbackToolExecutor, ToolDefinition, ToolOutcome};

const SERVER_NAME: &str = "libmcp";
const SERVER_VERSION: &str = "0.1.0";
const REQUEST_CANCELLED_CODE: i32 = -32800;

type McpService = StreamableHttpService<McpHandler, NeverSessionManager>;

pub struct RunningServer {
    pub port: u16,
    timeout: Duration,
    accept_cancel: CancellationToken,
    close_cancel: CancellationToken,
    ready: Arc<AtomicBool>,
    gate: Arc<CallbackGate>,
    events: EventsHub,
    runtime: Option<tokio::runtime::Runtime>,
    accept_task: Option<JoinHandle<()>>,
    advertisement: Option<Box<dyn Advertisement>>,
}

impl RunningServer {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn publish_event(&self, record: EventRecord) -> usize {
        self.events.publish(record)
    }

    #[cfg(test)]
    fn events(&self) -> EventsHub {
        self.events.clone()
    }

    pub fn stop(mut self) -> Result<(), ApiError> {
        self.shutdown(true)
    }

    fn shutdown(&mut self, close_gate: bool) -> Result<(), ApiError> {
        let deadline = Instant::now() + self.timeout;
        self.ready.store(false, Ordering::SeqCst);
        if close_gate {
            self.gate.close();
        }
        self.accept_cancel.cancel();
        let advertisement_error = self.unregister_advertisement();
        self.events.shutdown();
        let mut timed_out = close_gate && !self.gate.wait_for_zero(Some(remaining(deadline)));
        self.close_cancel.cancel();
        let mut task_error = None;
        if let (Some(runtime), Some(task)) = (self.runtime.as_ref(), self.accept_task.take()) {
            let wait = remaining(deadline);
            match runtime.block_on(async move { tokio::time::timeout(wait, task).await }) {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    task_error = Some(ApiError::runtime(format!(
                        "MCP accept task failed: {error}"
                    )));
                }
                Err(_) => timed_out = true,
            }
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(remaining(deadline));
        }
        if timed_out {
            return Err(ApiError::runtime("shutdown timed out"));
        }
        if let Some(error) = task_error {
            return Err(error);
        }
        if let Some(error) = advertisement_error {
            return Err(error);
        }
        Ok(())
    }

    fn unregister_advertisement(&mut self) -> Option<ApiError> {
        let mut advertisement = self.advertisement.take()?;
        match advertisement.unregister() {
            Ok(()) => None,
            Err(message) => Some(ApiError::runtime(format!(
                "mDNS unregistration failed: {message}"
            ))),
        }
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.ready.store(false, Ordering::SeqCst);
        self.accept_cancel.cancel();
        self.close_cancel.cancel();
        self.events.shutdown();
        let _ = self.unregister_advertisement();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(0));
        }
    }
}

fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

pub fn start(config: ServerConfig, gate: Arc<CallbackGate>) -> Result<RunningServer, ApiError> {
    start_with_advertiser(config, gate, &MdnsAdvertiser)
}

pub fn start_with_advertiser(
    config: ServerConfig,
    gate: Arc<CallbackGate>,
    advertiser: &dyn Advertiser,
) -> Result<RunningServer, ApiError> {
    start_with_advertiser_and_heartbeat(
        config,
        gate,
        advertiser,
        Duration::from_millis(HEARTBEAT_INTERVAL_MS),
    )
}

pub fn start_with_advertiser_and_heartbeat(
    config: ServerConfig,
    gate: Arc<CallbackGate>,
    advertiser: &dyn Advertiser,
    heartbeat: Duration,
) -> Result<RunningServer, ApiError> {
    let timeout = config.shutdown_timeout;
    let max_request_body_bytes = config.max_request_body_bytes;
    let bind_address = config.bind_address;
    let port = config.port;
    let mdns = config.mdns;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| ApiError::runtime(format!("could not build runtime: {error}")))?;
    let listener = runtime
        .block_on(TcpListener::bind(SocketAddr::new(bind_address, port)))
        .map_err(|error| {
            ApiError::runtime(format!(
                "failed to bind HTTP listener on {bind_address}:{port}: {error}"
            ))
        })?;
    let local_addr = listener
        .local_addr()
        .map_err(|error| ApiError::runtime(format!("failed to read HTTP listener address: {error}")))?;
    let tools: Vec<Tool> = config
        .tools
        .iter()
        .map(ToolDefinition::to_mcp_tool)
        .collect();
    let accept_cancel = CancellationToken::new();
    let close_cancel = CancellationToken::new();
    let ready = Arc::new(AtomicBool::new(false));
    let events = EventsHub::new(config.events.clone());
    let handler = McpHandler {
        tools: Arc::new(tools),
        executor: config.executor,
        semaphore: Arc::new(Semaphore::new(config.max_concurrent_tool_calls)),
        close_cancel: close_cancel.clone(),
        events: events.clone(),
        replay: config.event_replay.clone(),
        heartbeat,
        instructions: config.instructions,
    };
    let streamable_config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_stateless_protocol_metadata_required(true)
        .with_cancellation_token(close_cancel.clone())
        .with_max_request_body_bytes(max_request_body_bytes);
    let service = StreamableHttpService::new(
        move || Ok(handler.clone()),
        Arc::new(NeverSessionManager::default()),
        streamable_config,
    );
    ready.store(true, Ordering::SeqCst);
    let accept_task = runtime.spawn(accept_loop(
        listener,
        service,
        Arc::clone(&ready),
        max_request_body_bytes,
        accept_cancel.clone(),
        close_cancel.clone(),
        events.clone(),
    ));
    let mut running = RunningServer {
        port: local_addr.port(),
        timeout,
        accept_cancel,
        close_cancel,
        ready,
        gate,
        events,
        runtime: Some(runtime),
        accept_task: Some(accept_task),
        advertisement: None,
    };
    if let Some(mdns) = mdns {
        let record = ServiceRecord::from_config(&mdns, local_addr.ip(), local_addr.port());
        match advertiser.advertise(&record) {
            Ok(advertisement) => running.advertisement = Some(advertisement),
            Err(message) => {
                let _ = running.shutdown(false);
                return Err(ApiError::runtime(format!(
                    "mDNS advertisement failed: {message}"
                )));
            }
        }
    }
    Ok(running)
}

#[derive(Clone)]
struct McpHandler {
    tools: Arc<Vec<Tool>>,
    executor: Option<Arc<CallbackToolExecutor>>,
    semaphore: Arc<Semaphore>,
    close_cancel: CancellationToken,
    events: EventsHub,
    replay: Option<Arc<CallbackReplayExecutor>>,
    heartbeat: Duration,
    instructions: Option<String>,
}

impl ServerHandler for McpHandler {
    fn get_info(&self) -> McpServerConfig {
        let mut extensions = BTreeMap::new();
        let extension = self.events.definitions().extension_value();
        if let Some(object) = extension.as_object() {
            extensions.insert(EVENTS_EXTENSION.to_owned(), object.clone());
        }
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_extensions_with(extensions)
            .build();
        let config = McpServerConfig::new(capabilities)
            .with_server_info(Implementation::new(SERVER_NAME, SERVER_VERSION))
            .with_protocol_version(ProtocolVersion::V_2026_07_28);
        match &self.instructions {
            Some(instructions) => config.with_instructions(instructions.clone()),
            None => config,
        }
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Owned(vec![ProtocolVersion::V_2026_07_28])
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(
            self.tools.as_ref().clone(),
        )))
    }

    fn on_custom_request(
        &self,
        request: CustomRequest,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CustomResult, ErrorData>> + Send + '_ {
        let events = self.events.clone();
        let replay = self.replay.clone();
        let heartbeat = self.heartbeat;
        async move {
            match request.method.as_str() {
                EVENTS_LIST_METHOD => events.evaluate_events_list(request.params.as_ref()),
                EVENTS_STREAM_METHOD => {
                    let stream_request =
                        parse_events_stream_params(request.params.as_ref(), events.definitions())?;
                    stream_events(events, replay, stream_request, context, heartbeat).await
                }
                _ => Err(ErrorData::new(
                    ErrorCode::METHOD_NOT_FOUND,
                    "Method not found",
                    None,
                )),
            }
        }
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> + Send + '_ {
        let name = request.name.to_string();
        let arguments_json = Value::Object(request.arguments.unwrap_or_default()).to_string();
        let metadata_json = Value::Object(context.meta.0.0.clone()).to_string();
        let executor = self.executor.clone();
        let semaphore = Arc::clone(&self.semaphore);
        let cancel = self.close_cancel.clone();
        let request_cancel = context.ct.clone();
        async move {
            let permit = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    return Err(ErrorData::new(ErrorCode(REQUEST_CANCELLED_CODE), "Request cancelled", None));
                }
                _ = request_cancel.cancelled() => {
                    return Err(ErrorData::new(ErrorCode(REQUEST_CANCELLED_CODE), "Request cancelled", None));
                }
                permit = semaphore.acquire_owned() => {
                    permit.map_err(|_| ErrorData::internal_error("tool execution gate closed", None))?
                }
            };
            let task = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                match executor {
                    Some(executor) => executor.execute(&name, &arguments_json, &metadata_json),
                    None => ToolOutcome::error(format!("{name}: tool executor is not configured")),
                }
            });
            let outcome = tokio::select! {
                biased;
                _ = request_cancel.cancelled() => {
                    return Err(ErrorData::new(ErrorCode(REQUEST_CANCELLED_CODE), "Request cancelled", None));
                }
                joined = task => match joined {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        return Err(ErrorData::internal_error(
                            format!("tool execution task failed: {error}"),
                            None,
                        ));
                    }
                },
            };
            let block = ContentBlock::text(outcome.content);
            let result = if outcome.is_error {
                CallToolResult::error(vec![block])
            } else {
                CallToolResult::success(vec![block])
            };
            Ok(result.into())
        }
    }
}

async fn send_event_notification(
    peer: &Peer<RoleServer>,
    method: &str,
    params: Value,
) -> Result<(), ErrorData> {
    let notification =
        ServerNotification::CustomNotification(CustomNotification::new(method, Some(params)));
    peer.send_notification(notification)
        .await
        .map_err(|error| {
            ErrorData::internal_error(format!("event notification failed: {error}"), None)
        })
}

async fn stream_events(
    events: EventsHub,
    replay: Option<Arc<CallbackReplayExecutor>>,
    request: StreamRequest,
    context: RequestContext<RoleServer>,
    heartbeat: Duration,
) -> Result<CustomResult, ErrorData> {
    let subscription_id = context.id.clone().into_json_value();
    let request_key = request_key_from_request_id(&subscription_id);
    let mut subscription = events
        .subscribe(request.clone(), request_key)
        .map_err(|error| match error {
            SubscribeError::TooManySubscribers => ErrorData::new(
                ErrorCode(TOO_MANY_SUBSCRIBERS_CODE),
                "too many event streams",
                None,
            ),
        })?;
    let definitions = events.definitions().clone();
    let replay_request = request.clone();
    let plan = tokio::task::spawn_blocking(move || {
        run_replay(replay.as_deref(), &definitions, &replay_request)
    })
    .await
    .map_err(|error| {
        ErrorData::internal_error(format!("event replay task failed: {error}"), None)
    })?
    .map_err(|message| {
        ErrorData::internal_error(format!("event replay failed: {message}"), None)
    })?;
    let cursor = plan.cursor.clone();
    let truncated = plan.truncated;
    events.replay(subscription.id(), truncated, &plan.events);
    let interval = heartbeat_interval(heartbeat);
    let heartbeat_ms = interval.as_millis() as u64;
    let active = active_params(
        cursor.as_deref(),
        truncated,
        heartbeat_ms,
        &subscription_id,
    );
    send_event_notification(&context.peer, EVENTS_ACTIVE_METHOD, active).await?;
    let mut receiver = subscription
        .take_receiver()
        .ok_or_else(|| ErrorData::internal_error("event stream receiver unavailable", None))?;
    let mut heartbeat_tick = tokio::time::interval(interval);
    heartbeat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    heartbeat_tick.tick().await;
    let mut last_cursor = cursor;
    let cancel = subscription.cancel_token();
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                match subscription.termination() {
                    SubscriptionTermination::Cancelled => {
                        return Err(ErrorData::new(
                            ErrorCode(EVENT_CANCELLED_CODE),
                            "Request cancelled",
                            None,
                        ));
                    }
                    _ => {
                        let terminated = terminated_params(&subscription_id);
                        let _ = send_event_notification(
                            &context.peer,
                            EVENTS_TERMINATED_METHOD,
                            terminated,
                        )
                        .await;
                        return Err(ErrorData::internal_error("event stream terminated", None));
                    }
                }
            }
            _ = context.ct.cancelled() => {
                return Err(ErrorData::new(
                    ErrorCode(EVENT_CANCELLED_CODE),
                    "Request cancelled",
                    None,
                ));
            }
            maybe = receiver.recv() => {
                match maybe {
                    Some(record) => {
                        last_cursor = Some(record.cursor().to_owned());
                        let params = event_params(&record, &subscription_id);
                        send_event_notification(&context.peer, EVENTS_EVENT_METHOD, params).await?;
                    }
                    None => {
                        let terminated = terminated_params(&subscription_id);
                        let _ = send_event_notification(
                            &context.peer,
                            EVENTS_TERMINATED_METHOD,
                            terminated,
                        )
                        .await;
                        return Err(ErrorData::internal_error("event stream terminated", None));
                    }
                }
            }
            _ = heartbeat_tick.tick() => {
                let params = heartbeat_params(last_cursor.as_deref(), &subscription_id);
                send_event_notification(&context.peer, EVENTS_HEARTBEAT_METHOD, params).await?;
            }
        }
    }
}

fn response(
    status: StatusCode,
    content_type: &'static str,
    body: Bytes,
) -> Response<BoxBody<Bytes, Infallible>> {
    Response::builder()
        .status(status)
        .header("content-type", content_type)
        .body(Full::new(body).boxed())
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed()))
}

fn text_response(status: StatusCode, message: &'static str) -> Response<BoxBody<Bytes, Infallible>> {
    response(status, "text/plain", Bytes::from_static(message.as_bytes()))
}

async fn handle_request(
    request: Request<Incoming>,
    service: &mut McpService,
    ready: Arc<AtomicBool>,
    max_request_body_bytes: usize,
    events: &EventsHub,
) -> Result<Response<BoxBody<Bytes, Infallible>>, Infallible> {
    if request.uri().path() == "/health" {
        if request.method() != Method::GET {
            return Ok(text_response(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"));
        }
        if !ready.load(Ordering::SeqCst) {
            return Ok(text_response(StatusCode::SERVICE_UNAVAILABLE, "not ready"));
        }
        return Ok(response(
            StatusCode::OK,
            "application/json",
            Bytes::from_static(b"{\"status\":\"ok\"}"),
        ));
    }
    if request.uri().path() != "/mcp" {
        return Ok(text_response(StatusCode::NOT_FOUND, "not found"));
    }
    if request.method() != Method::POST {
        return service.call(request).await;
    }
    let (parts, body) = request.into_parts();
    let collected = match Limited::new(body, max_request_body_bytes).collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(_) => return Ok(text_response(StatusCode::PAYLOAD_TOO_LARGE, "payload too large")),
    };
    if let Some(request_key) = cancellation_request_id(&collected) {
        events.cancel_request(&request_key);
        return Ok(Response::builder()
            .status(StatusCode::ACCEPTED)
            .body(Full::new(Bytes::new()).boxed())
            .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed())));
    }
    let rebuilt = Request::from_parts(parts, Full::new(collected));
    service.call(rebuilt).await
}

async fn handle_connection(
    stream: TcpStream,
    service: McpService,
    ready: Arc<AtomicBool>,
    max_request_body_bytes: usize,
    close_cancel: CancellationToken,
    events: EventsHub,
) {
    let io = TokioIo::new(stream);
    let connection = http1::Builder::new().serve_connection(
        io,
        service_fn(move |request| {
            let mut service = service.clone();
            let ready = Arc::clone(&ready);
            let events = events.clone();
            async move {
                handle_request(request, &mut service, ready, max_request_body_bytes, &events).await
            }
        }),
    );
    tokio::pin!(connection);
    tokio::select! {
        _ = connection.as_mut() => {}
        _ = close_cancel.cancelled() => {
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        }
    }
}

async fn accept_loop(
    listener: TcpListener,
    service: McpService,
    ready: Arc<AtomicBool>,
    max_request_body_bytes: usize,
    accept_cancel: CancellationToken,
    close_cancel: CancellationToken,
    events: EventsHub,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = accept_cancel.cancelled() => break,
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        connections.spawn(handle_connection(
                            stream,
                            service.clone(),
                            Arc::clone(&ready),
                            max_request_body_bytes,
                            close_cancel.clone(),
                            events.clone(),
                        ));
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
            }
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
    while connections.join_next().await.is_some() {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::{IpAddr, SocketAddr, TcpStream};
    use std::sync::Mutex;
    use std::thread;

    use crate::error::STATUS_RUNTIME;
    use crate::events::{EventDefinitions, parse_events_json};
    use crate::options::{MdnsConfig, ServerConfig};

    struct FakeState {
        records: Mutex<Vec<ServiceRecord>>,
        health_ok: Mutex<Vec<bool>>,
        unregistered: Mutex<Vec<bool>>,
        fail_advertise: bool,
        fail_unregister: bool,
    }

    #[derive(Clone)]
    struct FakeAdvertiser {
        state: Arc<FakeState>,
    }

    impl FakeAdvertiser {
        fn new() -> Self {
            Self::with_failures(false, false)
        }

        fn with_failures(fail_advertise: bool, fail_unregister: bool) -> Self {
            Self {
                state: Arc::new(FakeState {
                    records: Mutex::new(Vec::new()),
                    health_ok: Mutex::new(Vec::new()),
                    unregistered: Mutex::new(Vec::new()),
                    fail_advertise,
                    fail_unregister,
                }),
            }
        }

        fn records(&self) -> Vec<ServiceRecord> {
            self.state
                .records
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn health_ok(&self) -> Vec<bool> {
            self.state
                .health_ok
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }

        fn unregistered(&self) -> Vec<bool> {
            self.state
                .unregistered
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone()
        }
    }

    struct FakeAdvertisement {
        state: Arc<FakeState>,
        index: usize,
    }

    impl Advertisement for FakeAdvertisement {
        fn unregister(&mut self) -> Result<(), String> {
            self.state
                .unregistered
                .lock()
                .unwrap_or_else(|p| p.into_inner())[self.index] = true;
            if self.state.fail_unregister {
                Err("fake unregister failure".to_owned())
            } else {
                Ok(())
            }
        }
    }

    impl Advertiser for FakeAdvertiser {
        fn advertise(&self, record: &ServiceRecord) -> Result<Box<dyn Advertisement>, String> {
            let health_ok = http_health_ok(record.address, record.port);
            let index = {
                let mut records = self
                    .state
                    .records
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                records.push(record.clone());
                records.len() - 1
            };
            self.state
                .health_ok
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(health_ok);
            self.state
                .unregistered
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(false);
            if self.state.fail_advertise {
                return Err("fake advertise failure".to_owned());
            }
            Ok(Box::new(FakeAdvertisement {
                state: Arc::clone(&self.state),
                index,
            }))
        }
    }

    fn http_health_ok(address: IpAddr, port: u16) -> bool {
        let Ok(mut stream) = TcpStream::connect(SocketAddr::new(address, port)) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let request =
            format!("GET /health HTTP/1.1\r\nHost: {address}:{port}\r\nConnection: close\r\n\r\n");
        if stream.write_all(request.as_bytes()).is_err() {
            return false;
        }
        let _ = stream.flush();
        let mut response = Vec::new();
        if stream.read_to_end(&mut response).is_err() {
            return false;
        }
        String::from_utf8_lossy(&response).starts_with("HTTP/1.1 200")
    }

    fn mdns_config() -> MdnsConfig {
        let mut txt = BTreeMap::new();
        txt.insert("path".to_owned(), "/mcp".to_owned());
        txt.insert("v".to_owned(), "1".to_owned());
        MdnsConfig {
            service_type: "_fake-mcp._tcp.local.".to_owned(),
            instance_name: "Fake Instance".to_owned(),
            host_name: "fake-host.local.".to_owned(),
            txt,
        }
    }

    fn test_config(mdns: Option<MdnsConfig>) -> ServerConfig {
        test_config_with_events(mdns, EventDefinitions::default())
    }

    fn test_config_with_events(mdns: Option<MdnsConfig>, events: EventDefinitions) -> ServerConfig {
        ServerConfig {
            bind_address: "127.0.0.1".parse().expect("loopback"),
            port: 0,
            tools: Vec::new(),
            executor: None,
            events,
            event_replay: None,
            mdns,
            instructions: None,
            max_concurrent_tool_calls: 1,
            shutdown_timeout: Duration::from_millis(2000),
            max_request_body_bytes: 1024 * 1024,
        }
    }

    fn read_until_contains(
        stream: &mut TcpStream,
        buffer: &mut Vec<u8>,
        needle: &str,
    ) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let text = String::from_utf8_lossy(buffer).to_string();
            if text.contains(needle) {
                return text;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {needle}: {text}");
            let mut chunk = [0_u8; 4096];
            match stream.read(&mut chunk) {
                Ok(0) => panic!("stream ended before {needle}: {text}"),
                Ok(count) => buffer.extend_from_slice(&chunk[..count]),
                Err(error)
                    if error.kind() == std::io::ErrorKind::WouldBlock
                        || error.kind() == std::io::ErrorKind::TimedOut => {}
                Err(error) => panic!("stream read failed: {error}"),
            }
        }
    }

    fn open_event_stream(port: u16, id: u64, name: &str) -> TcpStream {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": crate::events::EVENTS_STREAM_METHOD,
            "params": {
                "name": name,
                "arguments": {},
                "_meta": {
                    "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                    "io.modelcontextprotocol/clientCapabilities": {},
                    "io.modelcontextprotocol/clientInfo": {"name": "server-test", "version": "1.0"}
                }
            }
        })
        .to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: events/stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .expect("read timeout");
        stream.write_all(request.as_bytes()).expect("write request");
        stream.flush().expect("flush request");
        stream
    }

    fn wait_for_subscribers(events: &EventsHub, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if events.subscriber_count() == expected {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(events.subscriber_count(), expected);
    }

    #[test]
    fn event_stream_heartbeat_cancellation_and_disconnect_cleanup() {
        let definitions = parse_events_json(Some(
            &serde_json::json!([
                {
                    "name": "ping",
                    "description": "ping event",
                    "inputSchema": {"type": "object"}
                }
            ])
            .to_string(),
        ))
        .expect("definitions");
        let advertiser = FakeAdvertiser::new();
        let gate = Arc::new(CallbackGate::new());
        let running = start_with_advertiser_and_heartbeat(
            test_config_with_events(None, definitions),
            gate,
            &advertiser,
            Duration::from_millis(30),
        )
        .expect("start");
        let port = running.port();
        let events = running.events();
        let mut first = open_event_stream(port, 7, "ping");
        let mut buffer = Vec::new();
        let active = read_until_contains(&mut first, &mut buffer, "notifications/events/active");
        assert!(active.contains("\"heartbeatMs\":30"), "{active}");
        let heartbeat =
            read_until_contains(&mut first, &mut buffer, "notifications/events/heartbeat");
        assert!(heartbeat.contains("notifications/events/active"), "{heartbeat}");
        wait_for_subscribers(&events, 1);
        drop(first);
        wait_for_subscribers(&events, 0);

        let mut second = open_event_stream(port, 8, "ping");
        let mut buffer = Vec::new();
        read_until_contains(&mut second, &mut buffer, "notifications/events/active");
        wait_for_subscribers(&events, 1);
        let cancel_body = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": {"requestId": 8}
        })
        .to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nMCP-Protocol-Version: 2026-07-28\r\nMcp-Method: notifications/cancelled\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
            cancel_body.len(),
            cancel_body
        );
        let mut cancel_stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        cancel_stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        cancel_stream
            .write_all(request.as_bytes())
            .expect("write cancel");
        let mut response = Vec::new();
        cancel_stream.read_to_end(&mut response).expect("read cancel");
        assert!(
            String::from_utf8_lossy(&response).starts_with("HTTP/1.1 202"),
            "{}",
            String::from_utf8_lossy(&response)
        );
        let cancelled = read_until_contains(&mut second, &mut buffer, "-32800");
        assert!(cancelled.contains("Request cancelled"), "{cancelled}");
        wait_for_subscribers(&events, 0);
        drop(second);
        running.stop().expect("stop");
    }

    #[test]
    fn advertises_after_listener_readiness_with_host_supplied_record() {
        let advertiser = FakeAdvertiser::new();
        let gate = Arc::new(CallbackGate::new());
        let running =
            start_with_advertiser(test_config(Some(mdns_config())), gate, &advertiser)
                .expect("start");
        let port = running.port();
        assert_ne!(port, 0);
        let records = advertiser.records();
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.service_type, "_fake-mcp._tcp.local.");
        assert_eq!(record.instance_name, "Fake Instance");
        assert_eq!(record.host_name, "fake-host.local.");
        assert_eq!(
            record.address,
            "127.0.0.1".parse::<IpAddr>().expect("addr")
        );
        assert_eq!(record.port, port);
        assert_eq!(record.txt, mdns_config().txt);
        assert_eq!(advertiser.health_ok(), vec![true]);
        assert_eq!(advertiser.unregistered(), vec![false]);
        running.stop().expect("stop");
        assert_eq!(advertiser.unregistered(), vec![true]);
    }

    #[test]
    fn disabled_mdns_never_advertises() {
        let advertiser = FakeAdvertiser::new();
        let gate = Arc::new(CallbackGate::new());
        let running = start_with_advertiser(test_config(None), Arc::clone(&gate), &advertiser)
            .expect("start");
        assert_ne!(running.port(), 0);
        assert!(advertiser.records().is_empty());
        assert!(advertiser.unregistered().is_empty());
        running.stop().expect("stop");
        assert!(advertiser.records().is_empty());
        assert!(advertiser.unregistered().is_empty());
    }

    #[test]
    fn dropping_running_server_unregisters_advertisement() {
        let advertiser = FakeAdvertiser::new();
        let gate = Arc::new(CallbackGate::new());
        let running = start_with_advertiser(test_config(Some(mdns_config())), gate, &advertiser)
            .expect("start");
        assert_eq!(advertiser.unregistered(), vec![false]);
        drop(running);
        assert_eq!(advertiser.unregistered(), vec![true]);
    }

    #[test]
    fn registration_failure_returns_runtime_error_and_cleans_up_listener() {
        let advertiser = FakeAdvertiser::with_failures(true, false);
        let gate = Arc::new(CallbackGate::new());
        let error = match start_with_advertiser(
            test_config(Some(mdns_config())),
            Arc::clone(&gate),
            &advertiser,
        ) {
            Ok(_) => panic!("advertisement failure was accepted"),
            Err(error) => error,
        };
        assert_eq!(error.status, STATUS_RUNTIME);
        assert!(error.message.contains("mDNS advertisement failed"));
        let records = advertiser.records();
        assert_eq!(records.len(), 1);
        assert_eq!(advertiser.health_ok(), vec![true]);
        let record = &records[0];
        let mut connected = false;
        for _ in 0..20 {
            if TcpStream::connect(SocketAddr::new(record.address, record.port)).is_ok() {
                connected = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!connected);
        assert!(gate.enter().is_some());
    }

    #[test]
    fn unregistration_failure_is_returned_from_stop() {
        let advertiser = FakeAdvertiser::with_failures(false, true);
        let gate = Arc::new(CallbackGate::new());
        let running = start_with_advertiser(test_config(Some(mdns_config())), gate, &advertiser)
            .expect("start");
        let error = match running.stop() {
            Ok(()) => panic!("unregistration failure was accepted"),
            Err(error) => error,
        };
        assert_eq!(error.status, STATUS_RUNTIME);
        assert!(error.message.contains("mDNS unregistration failed"));
        assert_eq!(advertiser.unregistered(), vec![true]);
    }

    fn test_handler(instructions: Option<String>) -> McpHandler {
        McpHandler {
            tools: Arc::new(Vec::new()),
            executor: None,
            semaphore: Arc::new(Semaphore::new(1)),
            close_cancel: CancellationToken::new(),
            events: EventsHub::new(EventDefinitions::default()),
            replay: None,
            heartbeat: Duration::from_millis(HEARTBEAT_INTERVAL_MS),
            instructions,
        }
    }

    #[test]
    fn get_info_advertises_configured_instructions() {
        assert!(test_handler(None).get_info().instructions.is_none());
        let handler = test_handler(Some("Scheduled jobs finish asynchronously.".to_owned()));
        assert_eq!(
            handler.get_info().instructions.as_deref(),
            Some("Scheduled jobs finish asynchronously.")
        );
    }
}
