use std::borrow::Cow;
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
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorCode, ErrorData,
    Implementation, ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerCapabilities,
    ServerConfig as McpServerConfig, Tool,
};
use rmcp::service::RequestContext;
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
    runtime: Option<tokio::runtime::Runtime>,
    accept_task: Option<JoinHandle<()>>,
    advertisement: Option<Box<dyn Advertisement>>,
}

impl RunningServer {
    pub fn port(&self) -> u16 {
        self.port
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
    let handler = McpHandler {
        tools: Arc::new(tools),
        executor: config.executor,
        semaphore: Arc::new(Semaphore::new(config.max_concurrent_tool_calls)),
        close_cancel: close_cancel.clone(),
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
    ));
    let mut running = RunningServer {
        port: local_addr.port(),
        timeout,
        accept_cancel,
        close_cancel,
        ready,
        gate,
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
}

impl ServerHandler for McpHandler {
    fn get_info(&self) -> McpServerConfig {
        let capabilities = ServerCapabilities::builder().enable_tools().build();
        McpServerConfig::new(capabilities)
            .with_server_info(Implementation::new(SERVER_NAME, SERVER_VERSION))
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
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
    let rebuilt = Request::from_parts(parts, Full::new(collected));
    service.call(rebuilt).await
}

async fn handle_connection(
    stream: TcpStream,
    service: McpService,
    ready: Arc<AtomicBool>,
    max_request_body_bytes: usize,
    close_cancel: CancellationToken,
) {
    let io = TokioIo::new(stream);
    let connection = http1::Builder::new().serve_connection(
        io,
        service_fn(move |request| {
            let mut service = service.clone();
            let ready = Arc::clone(&ready);
            async move {
                handle_request(request, &mut service, ready, max_request_body_bytes).await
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
    use crate::events::EventDefinitions;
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
        ServerConfig {
            bind_address: "127.0.0.1".parse().expect("loopback"),
            port: 0,
            tools: Vec::new(),
            executor: None,
            events: EventDefinitions::default(),
            event_replay: None,
            mdns,
            max_concurrent_tool_calls: 1,
            shutdown_timeout: Duration::from_millis(2000),
            max_request_body_bytes: 1024 * 1024,
        }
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
}
