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
}

impl RunningServer {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn stop(mut self) -> Result<(), ApiError> {
        let deadline = Instant::now() + self.timeout;
        self.ready.store(false, Ordering::SeqCst);
        self.gate.close();
        self.accept_cancel.cancel();
        let mut timed_out = !self.gate.wait_for_zero(Some(remaining(deadline)));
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
        Ok(())
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        self.ready.store(false, Ordering::SeqCst);
        self.gate.close();
        self.accept_cancel.cancel();
        self.close_cancel.cancel();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(0));
        }
    }
}

fn remaining(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

pub fn start(config: ServerConfig, gate: Arc<CallbackGate>) -> Result<RunningServer, ApiError> {
    let timeout = config.shutdown_timeout;
    let max_request_body_bytes = config.max_request_body_bytes;
    let bind_address = config.bind_address;
    let port = config.port;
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
    Ok(RunningServer {
        port: local_addr.port(),
        timeout,
        accept_cancel,
        close_cancel,
        ready,
        gate,
        runtime: Some(runtime),
        accept_task: Some(accept_task),
    })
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
