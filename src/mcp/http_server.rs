//! Streamable HTTP transport and host, origin and bearer token policy for xpv MCP.

#![allow(clippy::print_stderr, reason = "MCP server diagnostics go to stderr")]

use super::{ProjectPolicy, XpvMcpServer};
use anyhow::{Context as _, Result, bail};
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use rmcp::task_manager::TaskManager;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;
use std::{env, fmt, io};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time;
use tokio_util::sync::CancellationToken;

const MAX_CONNECTIONS: usize = 128;
const HEADER_TIMEOUT: Duration = Duration::from_secs(20);
const DRAIN_TIMEOUT: Duration = Duration::from_secs(5);
const ACCEPT_BACKOFF: Duration = Duration::from_millis(250);

/// HTTP bind address and access policy resolved before opening the listener.
pub(crate) struct HttpOptions {
    host: String,
    port: u16,
    auth_token: Option<String>,
    security: HttpSecurityPolicy,
}

impl fmt::Debug for HttpOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpOptions")
            .field("host", &self.host)
            .field("port", &self.port)
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "[redacted]"),
            )
            .field("security", &self.security)
            .finish()
    }
}

impl HttpOptions {
    pub(super) fn from_env(host: String, port: u16) -> Result<Self> {
        let auth_token = env::var("XPV_MCP_AUTH_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let allowed_hosts = parse_csv_env(env::var("XPV_MCP_ALLOWED_HOSTS").ok().as_deref());
        let allowed_origins = parse_csv_env(env::var("XPV_MCP_ALLOWED_ORIGINS").ok().as_deref());

        let auth_mode = if auth_token.is_some() {
            AuthMode::BearerToken
        } else {
            AuthMode::None
        };

        let security = resolve_http_security(&host, &allowed_hosts, &allowed_origins, auth_mode).context(
            "xpv-mcp: invalid HTTP security configuration (set XPV_MCP_AUTH_TOKEN for non-loopback hosts)",
        )?;
        Ok(Self {
            host,
            port,
            auth_token,
            security,
        })
    }
}

pub(super) async fn run_http_server(
    policy: Arc<ProjectPolicy>,
    tasks: Arc<TaskManager>,
    options: HttpOptions,
) -> Result<()> {
    let bind_host = unbracket_host(&options.host);
    let listener = TcpListener::bind((bind_host, options.port))
        .await
        .with_context(|| {
            format!(
                "xpv-mcp: failed to bind HTTP listener on {bind_host} port {}",
                options.port
            )
        })?;
    let local = listener.local_addr()?;
    eprintln!("xpv mcp Streamable HTTP listening on http://{local}/mcp");

    let shutdown = CancellationToken::new();
    let mut config = StreamableHttpServerConfig::default().enforce_origin_validation();
    if !options.security.allowed_origins.is_empty() {
        config = config.with_allowed_origins(options.security.allowed_origins);
    }
    let wildcard_extra = match options.security.host_policy {
        HostPolicy::Static(hosts) => {
            config = config.with_allowed_hosts(hosts);
            None
        }
        HostPolicy::WildcardWithLocalIp { extra_hosts } => {
            // On 0.0.0.0 or :: only the accepted socket knows its local IP.
            // Check Host per connection because rmcp's static list cannot express it.
            config = config.disable_allowed_hosts();
            Some(extra_hosts)
        }
    };
    let service = StreamableHttpService::new(
        move || Ok(XpvMcpServer::new(Arc::clone(&policy), Arc::clone(&tasks))),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let endpoint = Arc::new(HttpEndpoint {
        service,
        auth_token: options.auth_token,
        wildcard_extra,
        shutdown,
    });
    let mut connections = JoinSet::new();
    let result = tokio::select! {
        signal = shutdown_signal() => signal.context("xpv-mcp: shutdown signal failed"),
        result = accept_connections(listener, &endpoint, &mut connections) => result,
    };
    endpoint.shutdown.cancel();
    let drain = async {
        while let Some(result) = connections.join_next().await {
            report_connection_exit(result);
        }
    };
    if time::timeout(DRAIN_TIMEOUT, drain).await.is_err() {
        connections.shutdown().await;
    }
    endpoint.service.config.cancellation_token.cancel();
    result
}

async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

struct HttpEndpoint {
    service: StreamableHttpService<XpvMcpServer, LocalSessionManager>,
    auth_token: Option<String>,
    wildcard_extra: Option<Vec<String>>,
    shutdown: CancellationToken,
}

async fn accept_connections(
    listener: TcpListener,
    endpoint: &Arc<HttpEndpoint>,
    connections: &mut JoinSet<()>,
) -> Result<()> {
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let permit = Arc::clone(&permits).acquire_owned().await?;
        let (stream, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                eprintln!("xpv-mcp: HTTP accept failed: {err}");
                match err.kind() {
                    io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::Interrupted => {}
                    io::ErrorKind::InvalidInput | io::ErrorKind::NotConnected => {
                        return Err(err.into());
                    }
                    // Descriptor exhaustion (EMFILE/ENFILE) has no portable ErrorKind.
                    _ => time::sleep(ACCEPT_BACKOFF).await,
                }
                continue;
            }
        };
        while let Some(result) = connections.try_join_next() {
            report_connection_exit(result);
        }
        let endpoint = Arc::clone(endpoint);
        connections.spawn(async move {
            let _permit = permit;
            serve_connection(stream, endpoint).await;
        });
    }
}

fn report_connection_exit(result: Result<(), tokio::task::JoinError>) {
    if let Err(err) = result {
        eprintln!("xpv-mcp: HTTP connection task failed: {err}");
    }
}

async fn serve_connection(stream: TcpStream, endpoint: Arc<HttpEndpoint>) {
    let local_ip = match stream.local_addr() {
        Ok(addr) => addr.ip(),
        Err(err) => {
            eprintln!("xpv-mcp: cannot determine local HTTP address: {err}");
            return;
        }
    };
    let handler = service_fn(|req| handle_http_request(req, &endpoint, local_ip));
    let connection = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .serve_connection(TokioIo::new(stream), handler);
    tokio::pin!(connection);
    tokio::select! {
        _ = &mut connection => {}
        () = endpoint.shutdown.cancelled() => {
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        }
    }
}

async fn handle_http_request(
    req: Request<Incoming>,
    endpoint: &HttpEndpoint,
    local_ip: IpAddr,
) -> Result<Response<http_body_util::combinators::BoxBody<Bytes, Infallible>>, Infallible> {
    if let Some(expected) = endpoint.auth_token.as_deref()
        && !authorized(req.headers(), expected)
    {
        return Ok(plain_response(
            StatusCode::UNAUTHORIZED,
            "xpv-mcp: missing or invalid Bearer token",
        ));
    }
    if let Some(extra_hosts) = endpoint.wildcard_extra.as_deref()
        && let Err((status, msg)) =
            check_wildcard_host_header(req.uri(), req.headers(), local_ip, extra_hosts)
    {
        return Ok(plain_response(status, msg));
    }
    if req.uri().path() != "/mcp" {
        return Ok(plain_response(
            StatusCode::NOT_FOUND,
            "xpv-mcp: POST/GET/DELETE /mcp",
        ));
    }
    Ok(endpoint.service.handle(req).await)
}

fn plain_response(
    status: StatusCode,
    body: impl Into<Bytes>,
) -> Response<http_body_util::combinators::BoxBody<Bytes, Infallible>> {
    let mut response = Response::new(Full::new(body.into()).boxed());
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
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

fn unbracket_host(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host)
}

fn normalize_host_str(host: &str) -> String {
    let cleaned = unbracket_host(host.trim());
    if let Ok(ip) = cleaned.parse::<IpAddr>() {
        ip.to_canonical().to_string()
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

fn extend_allowed_hosts(hosts: &mut Vec<String>, configured: &[String]) {
    for raw in configured {
        let host = normalize_host_str(raw);
        if !host.is_empty() && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
}

fn resolve_http_security(
    bind_host: &str,
    configured_hosts: &[String],
    configured_origins: &[String],
    auth_mode: AuthMode,
) -> Result<HttpSecurityPolicy> {
    let mut hosts: Vec<String> = LOOPBACK_HOSTS.into_iter().map(ToOwned::to_owned).collect();
    match auth_mode {
        AuthMode::None => {
            if !is_loopback_host(bind_host) {
                bail!(
                    "HTTP transport on non-loopback host '{bind_host}' requires an authentication token."
                );
            }
            if let Some(entry) = configured_hosts
                .iter()
                .find(|host| !is_loopback_authority(host))
            {
                bail!("non-loopback allowed host '{entry}' requires an authentication token.");
            }
        }
        AuthMode::BearerToken if is_wildcard_host(bind_host) => {
            let mut extra_hosts = Vec::new();
            extend_allowed_hosts(&mut extra_hosts, configured_hosts);
            return Ok(HttpSecurityPolicy {
                host_policy: HostPolicy::WildcardWithLocalIp { extra_hosts },
                allowed_origins: configured_origins.to_vec(),
            });
        }
        AuthMode::BearerToken => {
            let bind = normalize_host_str(bind_host);
            if !bind.is_empty() && !hosts.contains(&bind) {
                hosts.push(bind);
            }
        }
    }
    extend_allowed_hosts(&mut hosts, configured_hosts);
    Ok(HttpSecurityPolicy {
        host_policy: HostPolicy::Static(hosts),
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
    let local_str = local_ip.to_canonical().to_string();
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
mod host_policy_tests;
