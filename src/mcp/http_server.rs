//! Streamable HTTP transport and host, origin and bearer token policy for xpv MCP.

use super::{ProjectPolicy, XpvMcpServer};
use anyhow::{Context as _, Result, bail};
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt as _, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use rmcp::task_manager::TaskManager;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::{env, sync::Arc};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tower_service::Service as _;

/// Only HTTP sessions read credentials. Keep the token out of debug output.
pub(crate) struct HttpOptions {
    host: String,
    port: u16,
    auth_token: Option<String>,
    security: HttpSecurityPolicy,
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
    let bind_addr = format!("{}:{}", options.host, options.port);
    let listener = TcpListener::bind(&bind_addr)
        .await
        .with_context(|| format!("xpv-mcp: failed to bind HTTP listener on {bind_addr}"))?;
    let local: SocketAddr = listener.local_addr()?;
    eprintln!("xpv mcp Streamable HTTP listening on http://{local}/mcp");

    let ct = CancellationToken::new();
    let mut config = StreamableHttpServerConfig::default()
        .with_cancellation_token(ct.child_token())
        .enforce_origin_validation();
    if !options.security.allowed_origins.is_empty() {
        config = config.with_allowed_origins(options.security.allowed_origins);
    }
    let wildcard_extra: Option<Arc<[String]>> = match options.security.host_policy {
        HostPolicy::Static(hosts) => {
            config = config.with_allowed_hosts(hosts);
            None
        }
        HostPolicy::WildcardWithLocalIp { extra_hosts } => {
            config = config.disable_allowed_hosts();
            Some(Arc::from(extra_hosts))
        }
    };
    let factory_tasks = Arc::clone(&tasks);
    let service = Arc::new(StreamableHttpService::new(
        move || {
            Ok(XpvMcpServer::new(
                Arc::clone(&policy),
                Arc::clone(&factory_tasks),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        config,
    ));
    let auth_token = options.auth_token.map(Arc::<str>::from);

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

fn normalize_host_str(host: &str) -> String {
    let cleaned = host.trim().trim_start_matches('[').trim_end_matches(']');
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
            return Ok(HttpSecurityPolicy {
                host_policy: HostPolicy::WildcardWithLocalIp {
                    extra_hosts: configured_hosts.to_vec(),
                },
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
    for entry in configured_hosts {
        if !hosts.contains(entry) {
            hosts.push(entry.clone());
        }
    }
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
