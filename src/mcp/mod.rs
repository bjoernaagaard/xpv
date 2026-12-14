//! MCP `2026-07-28` server for `xpv` built on the official Rust `rmcp` SDK.
//!
//! Spins up a Tokio runtime only when `xpv mcp` is invoked, keeping all CLI subcommands
//! synchronous and stateless while unlocking MCP `2026-07-28` (`server/discover`, inline PNG
//! images, SEP-2663 tasks, SEP-2549 caching, JSON Schema 2020-12 structured
//! outputs, MRTR roots, and opt-in Streamable HTTP with bearer-token protection off loopback).

mod root;
mod surfaces;
mod tools;

use std::convert::Infallible;
use std::env;
use std::fmt;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use clap::ValueEnum;
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rmcp::ErrorData as McpError;
use rmcp::handler::server::common::reject_cursor;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CancelTaskParams, CompleteRequestParams,
    CompleteResult, GetPromptRequestParams, GetPromptResponse, GetTaskParams, GetTaskResult,
    Implementation, ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ProtocolVersion, ReadResourceRequestParams,
    ReadResourceResponse, ServerCapabilities, ServerConfig, Tool, UpdateTaskParams,
};
use rmcp::service::{RequestContext, RoleServer, ServerInitializeError};
use rmcp::task_manager::TaskManager;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ServerHandler, ServiceExt as _};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_service::Service as _;

use self::root::{ProjectPolicy, ProjectRoot};

const WEBSITE_URL: &str = "https://xpv.dynd.ai/";
pub(super) const STATIC_CACHE_TTL_MS: u64 = 3_600_000;

/// Wire transport for `xpv mcp`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum McpTransport {
    #[default]
    Stdio,
    Http,
}

/// Runtime options for `xpv mcp`, resolved from CLI flags and environment variables.
#[derive(Debug, Clone)]
pub(crate) struct McpOptions {
    pub(crate) transport: McpTransport,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) auth_token: Option<String>,
    security: HttpSecurityPolicy,
}

impl McpOptions {
    /// Resolves effective options using `XPV_MCP_ROOT`, `XPV_MCP_USE_CLIENT_ROOTS`, `XPV_MCP_AUTH_TOKEN`, `XPV_MCP_ALLOWED_HOSTS`, and `XPV_MCP_ALLOWED_ORIGINS`.
    ///
    /// # Errors
    ///
    /// Returns an error if the root directory is invalid or HTTP security invariants are violated.
    pub(crate) fn resolve(
        root_flag: Option<PathBuf>,
        transport: McpTransport,
        host: String,
        port: u16,
    ) -> Result<(ProjectPolicy, Self)> {
        let auth_token = env::var("XPV_MCP_AUTH_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let allowed_hosts = parse_csv_env(env::var("XPV_MCP_ALLOWED_HOSTS").ok().as_deref());
        let allowed_origins = parse_csv_env(env::var("XPV_MCP_ALLOWED_ORIGINS").ok().as_deref());
        let env_root = env::var("XPV_MCP_ROOT")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let use_client_roots =
            env::var("XPV_MCP_USE_CLIENT_ROOTS").is_ok_and(|v| !v.trim().is_empty() && v != "0");

        let chosen_root = root_flag.or(env_root);
        let policy = if let Some(dir) = &chosen_root {
            ProjectPolicy::Fixed(ProjectRoot::at(dir)?)
        } else if use_client_roots {
            if transport == McpTransport::Http {
                bail!(
                    "xpv-mcp: HTTP transport requires a server-selected project root. Set --root or XPV_MCP_ROOT."
                );
            }
            ProjectPolicy::ClientRoots
        } else {
            let cwd = env::current_dir().context("xpv-mcp: failed to read working directory")?;
            ProjectPolicy::Fixed(ProjectRoot::at(&cwd)?)
        };

        let auth_mode = if auth_token.is_some() {
            AuthMode::BearerToken
        } else {
            AuthMode::None
        };
        let security = if transport == McpTransport::Http {
            resolve_http_security(&host, &allowed_hosts, &allowed_origins, auth_mode).with_context(
                || "xpv-mcp: invalid HTTP security configuration (set XPV_MCP_AUTH_TOKEN for non-loopback hosts)",
            )?
        } else {
            HttpSecurityPolicy {
                host_policy: HostPolicy::Static(
                    LOOPBACK_HOSTS.into_iter().map(ToOwned::to_owned).collect(),
                ),
                enforce_origin: true,
                allowed_origins,
            }
        };

        let opts = Self {
            transport,
            host,
            port,
            auth_token,
            security,
        };
        Ok((policy, opts))
    }
}

/// MCP `ServerHandler` implementation for `xpv`.
#[derive(Clone)]
struct XpvMcpServer {
    policy: Arc<ProjectPolicy>,
    tasks: Arc<TaskManager>,
}

impl fmt::Debug for XpvMcpServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XpvMcpServer")
            .field("policy", &self.policy)
            .field("running_tasks", &self.tasks.running_task_count())
            .finish()
    }
}

impl XpvMcpServer {
    fn new(policy: Arc<ProjectPolicy>, tasks: Arc<TaskManager>) -> Self {
        Self { policy, tasks }
    }
}

impl ServerHandler for XpvMcpServer {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .enable_prompts()
            .enable_completions()
            .enable_tasks()
            .build();
        let info = Implementation::new("xpv", env!("CARGO_PKG_VERSION"))
            .with_title("xpv — Visual-First 19-Book Presentation Inspector")
            .with_website_url(WEBSITE_URL);
        ServerConfig::new(capabilities)
            .with_server_info(info)
            .with_instructions(server_instructions())
            .with_protocol_version(ProtocolVersion::LATEST)
    }

    fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, McpError>> + Send + '_ {
        std::future::ready(reject_cursor(request.as_ref()).map(|()| tools::list_tools()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        tools::get_tool(name)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        tools::call_tool(request, context, &self.policy, &self.tasks).await
    }

    fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourcesResult, McpError>> + Send + '_ {
        std::future::ready(reject_cursor(request.as_ref()).map(|()| surfaces::list_resources()))
    }

    fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListResourceTemplatesResult, McpError>> + Send + '_ {
        std::future::ready(
            reject_cursor(request.as_ref()).map(|()| surfaces::list_resource_templates()),
        )
    }

    fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ReadResourceResponse, McpError>> + Send + '_ {
        std::future::ready(surfaces::read_resource(&request.uri).map(Into::into))
    }

    fn list_prompts(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListPromptsResult, McpError>> + Send + '_ {
        std::future::ready(reject_cursor(request.as_ref()).map(|()| surfaces::list_prompts()))
    }

    fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetPromptResponse, McpError>> + Send + '_ {
        std::future::ready(surfaces::get_prompt(&request).map(Into::into))
    }

    fn complete(
        &self,
        request: CompleteRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CompleteResult, McpError>> + Send + '_ {
        std::future::ready(surfaces::complete(&request))
    }

    fn get_task(
        &self,
        request: GetTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<GetTaskResult, McpError>> + Send + '_ {
        std::future::ready(
            self.tasks
                .get_task(&request.task_id)
                .map(GetTaskResult::new),
        )
    }

    fn update_task(
        &self,
        request: UpdateTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + Send + '_ {
        std::future::ready(
            self.tasks
                .update_task(&request.task_id, request.input_responses),
        )
    }

    fn cancel_task(
        &self,
        request: CancelTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + Send + '_ {
        std::future::ready(self.tasks.cancel_task(&request.task_id))
    }
}

fn server_instructions() -> String {
    "xpv inspects rendered charts, tables, dashboards, and Python/TypeScript source files \
     against 19 visualization and typography books using headless Chrome DOM/SVG/pixel checks, \
     WCAG/CVD color science, and AST rules. Every workflow runs directly through this server's \
     tools.\n\
     - Call `look_inspect(target, viewport, theme)` to render and audit a local file or URL; it \
       returns structured defects plus the inline PNG screenshot (pass `background: true` on \
       task-capable clients for async renders, or `static_only: true` for Python/TS AST only).\n\
     - Fix every `wrong` defect first, then `bad`, then `ugly`. Save a before screenshot and \
       verify visual deltas with `look_compare(before, after, include_images=true)`.\n\
     - Call `color_check(colors, background)` to validate palettes for WCAG 2.1 contrast, OKLCH \
       saturation, and CVD collisions.\n\
     - Call `book_rule(id|query|tier|workflow)` for 19-book citations, and `starter_init(lang, \
       lib)` to scaffold zero-defect starters (also readable at `xpv://starters/{lang}/{lib}`, \
       `xpv://rules/{id}`, and `xpv://conflicts`).\n\
     - Call `sidecar` to write `.xpd/indexes/xpv.json` so xpd `find` can search xpv APIs."
        .to_string()
}

/// Runs the `xpv` MCP server on a dedicated Tokio runtime (stdio or Streamable HTTP).
///
/// # Errors
///
/// Returns an error if the Tokio runtime, transport binding, or server initialization fails.
pub(crate) fn run_mcp_server(policy: ProjectPolicy, options: McpOptions) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("xpv-mcp: failed to build tokio runtime")?;
    runtime.block_on(run_mcp_async(policy, options))
}

async fn run_mcp_async(policy: ProjectPolicy, options: McpOptions) -> Result<()> {
    let policy = Arc::new(policy);
    let tasks = Arc::new(TaskManager::new());
    match options.transport {
        McpTransport::Stdio => {
            let server = XpvMcpServer::new(Arc::clone(&policy), Arc::clone(&tasks));
            match server.serve(rmcp::transport::stdio()).await {
                Ok(running) => {
                    let _ = running.waiting().await;
                    tasks.shutdown();
                    Ok(())
                }
                Err(ServerInitializeError::ConnectionClosed(_)) => {
                    tasks.shutdown();
                    Ok(())
                }
                Err(err) => {
                    tasks.shutdown();
                    Err(anyhow::anyhow!(
                        "xpv-mcp: stdio initialization failed: {err}"
                    ))
                }
            }
        }
        McpTransport::Http => run_http_server(policy, tasks, &options).await,
    }
}

async fn run_http_server(
    policy: Arc<ProjectPolicy>,
    tasks: Arc<TaskManager>,
    options: &McpOptions,
) -> Result<()> {
    let bind_addr = format!("{}:{}", options.host, options.port);
    let listener = TcpListener::bind(&bind_addr)
        .await
        .with_context(|| format!("xpv-mcp: failed to bind HTTP listener on {bind_addr}"))?;
    let local: SocketAddr = listener.local_addr()?;
    eprintln!("xpv mcp Streamable HTTP listening on http://{local}/mcp");

    let ct = CancellationToken::new();
    let mut config =
        StreamableHttpServerConfig::default().with_cancellation_token(ct.child_token());
    if options.security.enforce_origin {
        config = config.enforce_origin_validation();
    }
    if !options.security.allowed_origins.is_empty() {
        config = config.with_allowed_origins(options.security.allowed_origins.clone());
    }
    let wildcard_extra: Option<Arc<[String]>> = match &options.security.host_policy {
        HostPolicy::Static(hosts) => {
            config = config.with_allowed_hosts(hosts.clone());
            None
        }
        HostPolicy::WildcardWithLocalIp { extra_hosts } => {
            config = config.disable_allowed_hosts();
            Some(Arc::from(extra_hosts.as_slice()))
        }
    };
    let factory_policy = Arc::clone(&policy);
    let factory_tasks = Arc::clone(&tasks);
    let service = Arc::new(StreamableHttpService::new(
        move || {
            Ok(XpvMcpServer::new(
                Arc::clone(&factory_policy),
                Arc::clone(&factory_tasks),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        config,
    ));
    let auth_token = options.auth_token.clone().map(Arc::<str>::from);

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                ct.cancel();
                tasks.shutdown();
                return Ok(());
            }
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                let local_ip = stream.local_addr().map_or(local.ip(), |addr| addr.ip());
                let svc = Arc::clone(&service);
                let conn_ctx = HttpConnContext {
                    auth_token: auth_token.clone(),
                    wildcard_extra: wildcard_extra.clone(),
                    local_ip,
                };
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let handler = service_fn(move |req: Request<Incoming>| {
                        let svc = Arc::clone(&svc);
                        let ctx = conn_ctx.clone();
                        async move { handle_http_request(req, svc, ctx).await }
                    });
                    let _ = http1::Builder::new().serve_connection(io, handler).await;
                });
            }
        }
    }
}

#[derive(Clone)]
struct HttpConnContext {
    auth_token: Option<Arc<str>>,
    wildcard_extra: Option<Arc<[String]>>,
    local_ip: IpAddr,
}

async fn handle_http_request(
    req: Request<Incoming>,
    service: Arc<StreamableHttpService<XpvMcpServer, LocalSessionManager>>,
    ctx: HttpConnContext,
) -> Result<Response<http_body_util::combinators::BoxBody<Bytes, Infallible>>, Infallible> {
    if let Some(expected) = ctx.auth_token.as_deref()
        && !authorized(req.headers(), expected)
    {
        return Ok(plain_response(
            StatusCode::UNAUTHORIZED,
            "xpv-mcp: missing or invalid Bearer token",
        ));
    }
    if let Some(extra_hosts) = ctx.wildcard_extra.as_deref()
        && let Err((status, msg)) =
            check_wildcard_host_header(req.uri(), req.headers(), ctx.local_ip, extra_hosts)
    {
        return Ok(plain_response(status, msg));
    }
    if req.uri().path() != "/mcp" {
        return Ok(plain_response(
            StatusCode::NOT_FOUND,
            "xpv-mcp: POST/GET/DELETE /mcp",
        ));
    }
    let mut svc = (*service).clone();
    match svc.call(req).await {
        Ok(resp) => Ok(resp),
        Err(err) => Ok(plain_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("xpv-mcp: http service error: {err}"),
        )),
    }
}

fn plain_response(
    status: StatusCode,
    body: impl Into<Bytes>,
) -> Response<http_body_util::combinators::BoxBody<Bytes, Infallible>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Full::new(body.into()).boxed())
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new()).boxed()))
}

fn authorized(headers: &http::HeaderMap, expected: &str) -> bool {
    let Some(actual) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    else {
        return false;
    };
    constant_time_eq(actual.as_bytes(), expected.as_bytes())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&a, &b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "::1"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthMode {
    None,
    BearerToken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum HostPolicy {
    Static(Vec<String>),
    WildcardWithLocalIp { extra_hosts: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HttpSecurityPolicy {
    host_policy: HostPolicy,
    enforce_origin: bool,
    allowed_origins: Vec<String>,
}

fn parse_csv_env(raw: Option<&str>) -> Vec<String> {
    raw.into_iter()
        .flat_map(|s| s.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn normalize_ip_addr(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        IpAddr::V4(v4) => IpAddr::V4(v4),
    }
}

fn normalize_host_str(host: &str) -> String {
    let cleaned = host.trim().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = cleaned.parse::<IpAddr>() {
        normalize_ip_addr(ip).to_string()
    } else {
        cleaned.to_ascii_lowercase()
    }
}

fn is_loopback_host(host: &str) -> bool {
    let cleaned = normalize_host_str(host);
    if cleaned == "localhost" {
        return true;
    }
    cleaned.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn is_wildcard_host(host: &str) -> bool {
    let cleaned = normalize_host_str(host);
    cleaned
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.is_unspecified())
}

fn parse_authority_host_port(raw: &str) -> Option<(String, Option<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(authority) = http::uri::Authority::try_from(trimmed) {
        return Some((normalize_host_str(authority.host()), authority.port_u16()));
    }
    let normalized = normalize_host_str(trimmed);
    normalized
        .parse::<IpAddr>()
        .ok()
        .map(|ip| (ip.to_string(), None))
}

fn is_loopback_authority(authority: &str) -> bool {
    parse_authority_host_port(authority).is_some_and(|(host, _)| is_loopback_host(&host))
}

fn resolve_http_security(
    bind_host: &str,
    configured_hosts: &[String],
    configured_origins: &[String],
    auth_mode: AuthMode,
) -> Result<HttpSecurityPolicy> {
    if auth_mode == AuthMode::None {
        if !is_loopback_host(bind_host) {
            bail!(
                "HTTP transport on non-loopback host '{bind_host}' requires an authentication token."
            );
        }
        let mut hosts: Vec<String> = LOOPBACK_HOSTS.into_iter().map(ToOwned::to_owned).collect();
        for entry in configured_hosts {
            if !is_loopback_authority(entry) {
                bail!("non-loopback allowed host '{entry}' requires an authentication token.");
            }
            if !hosts.iter().any(|h| h == entry) {
                hosts.push(entry.clone());
            }
        }
        return Ok(HttpSecurityPolicy {
            host_policy: HostPolicy::Static(hosts),
            enforce_origin: true,
            allowed_origins: configured_origins.to_vec(),
        });
    }

    if is_wildcard_host(bind_host) {
        return Ok(HttpSecurityPolicy {
            host_policy: HostPolicy::WildcardWithLocalIp {
                extra_hosts: configured_hosts.to_vec(),
            },
            enforce_origin: true,
            allowed_origins: configured_origins.to_vec(),
        });
    }

    let mut hosts: Vec<String> = LOOPBACK_HOSTS.into_iter().map(ToOwned::to_owned).collect();
    let normalized_bind = normalize_host_str(bind_host);
    if !normalized_bind.is_empty() && !hosts.iter().any(|h| h == &normalized_bind) {
        hosts.push(normalized_bind);
    }
    for entry in configured_hosts {
        if !hosts.iter().any(|h| h == entry) {
            hosts.push(entry.clone());
        }
    }
    Ok(HttpSecurityPolicy {
        host_policy: HostPolicy::Static(hosts),
        enforce_origin: true,
        allowed_origins: configured_origins.to_vec(),
    })
}

fn check_wildcard_host_header(
    uri: &http::Uri,
    headers: &http::HeaderMap,
    local_ip: IpAddr,
    extra_hosts: &[String],
) -> Result<(), (StatusCode, &'static str)> {
    let (host, port) = extract_request_authority(uri, headers)?;
    let local_str = normalize_ip_addr(local_ip).to_string();
    if is_loopback_host(&host) || host == local_str {
        return Ok(());
    }
    let matched = extra_hosts
        .iter()
        .filter_map(|raw| parse_authority_host_port(raw))
        .any(|(allowed_host, allowed_port)| {
            allowed_host == host && allowed_port.is_none_or(|expected| port == Some(expected))
        });
    if matched {
        Ok(())
    } else {
        Err((
            StatusCode::FORBIDDEN,
            "Forbidden: Host header is not allowed",
        ))
    }
}

fn extract_request_authority(
    uri: &http::Uri,
    headers: &http::HeaderMap,
) -> Result<(String, Option<u16>), (StatusCode, &'static str)> {
    if let Some(raw) = headers.get(header::HOST) {
        let host_str = raw.to_str().map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                "Bad Request: Invalid Host header encoding",
            )
        })?;
        let authority = http::uri::Authority::try_from(host_str)
            .map_err(|_| (StatusCode::BAD_REQUEST, "Bad Request: Invalid Host header"))?;
        return Ok((normalize_host_str(authority.host()), authority.port_u16()));
    }
    let authority = uri
        .authority()
        .ok_or((StatusCode::BAD_REQUEST, "Bad Request: missing Host header"))?;
    Ok((normalize_host_str(authority.host()), authority.port_u16()))
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_http_security.rs"]
mod http_security_tests;
