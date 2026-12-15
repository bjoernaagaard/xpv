//! MCP `2026-07-28` server for `xpv` built on the official Rust `rmcp` SDK.
//!
//! Spins up a Tokio runtime only when `xpv mcp` is invoked, keeping all CLI subcommands
//! synchronous and stateless while unlocking MCP `2026-07-28` (`server/discover`, inline PNG
//! images, SEP-2663 tasks, SEP-2549 caching, JSON Schema 2020-12 structured
//! outputs, MRTR roots, and opt-in Streamable HTTP with bearer-token protection off loopback).

mod http_server;
mod root;
mod surfaces;
mod tools;

use std::collections::BTreeSet;
use std::env;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result, bail};
use clap::ValueEnum;
use rmcp::ErrorData as McpError;
use rmcp::handler::server::common::reject_cursor;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CancelTaskParams, CompleteRequestParams,
    CompleteResult, GetPromptRequestParams, GetPromptResponse, GetTaskParams, GetTaskResult,
    Implementation, InitializeRequestParams, InitializeResult, ListPromptsResult,
    ListResourceTemplatesResult, ListResourcesResult, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ReadResourceRequestParams, ReadResourceResponse, ServerCapabilities,
    ServerConfig, Tool, UpdateTaskParams,
};
use rmcp::service::{RequestContext, RoleServer, ServerInitializeError};
use rmcp::task_manager::TaskManager;
use rmcp::{ServerHandler, ServiceExt as _};

use self::http_server::{HttpOptions, run_http_server};
use self::root::{ProjectPolicy, ProjectRoot};
use crate::init::bundled_starters;

const WEBSITE_URL: &str = "https://xpv.dynd.ai/";
const STATIC_CACHE_TTL_MS: u64 = 3_600_000;

fn starter_libraries(lang: Option<&str>) -> BTreeSet<&'static str> {
    bundled_starters()
        .iter()
        .filter(|s| lang.is_none_or(|lang| s.lang.eq_ignore_ascii_case(lang)))
        .map(|s| s.lib)
        .collect()
}

fn starter_library_description() -> String {
    let libraries = starter_libraries(None)
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    format!("Target library ({libraries}).")
}

fn mcp_message(error: impl fmt::Display) -> String {
    let message = error.to_string();
    if message.starts_with("xpv-mcp: ") {
        message
    } else {
        format!("xpv-mcp: {message}")
    }
}

fn internal_error(error: impl fmt::Display) -> McpError {
    McpError::internal_error(mcp_message(error), None)
}

fn invalid_params(error: impl fmt::Display) -> McpError {
    McpError::invalid_params(mcp_message(error), None)
}

/// Wire transport for `xpv mcp`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub(crate) enum McpTransport {
    #[default]
    Stdio,
    Http,
}

/// Runtime options for `xpv mcp`, resolved from CLI flags and environment variables.
#[derive(Debug)]
pub(crate) enum McpOptions {
    Stdio,
    Http(HttpOptions),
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

        let options = match transport {
            McpTransport::Stdio => Self::Stdio,
            McpTransport::Http => Self::Http(HttpOptions::from_env(host, port)?),
        };
        Ok((policy, options))
    }
}

struct XpvMcpServer {
    policy: Arc<ProjectPolicy>,
    stateless_tasks: Arc<TaskManager>,
    session_tasks: OnceLock<TaskManager>,
}

impl fmt::Debug for XpvMcpServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XpvMcpServer")
            .field("policy", &self.policy)
            .field("running_tasks", &self.tasks().running_task_count())
            .finish_non_exhaustive()
    }
}

impl XpvMcpServer {
    fn new(policy: Arc<ProjectPolicy>, stateless_tasks: Arc<TaskManager>) -> Self {
        Self {
            policy,
            stateless_tasks,
            session_tasks: OnceLock::new(),
        }
    }

    fn tasks(&self) -> &TaskManager {
        // SEP-2567 gives each 2026 HTTP request a fresh handler, so polling
        // must share the task registry. Legacy sessions own one handler each.
        self.session_tasks.get().unwrap_or(&self.stateless_tasks)
    }
}

impl Drop for XpvMcpServer {
    fn drop(&mut self) {
        if let Some(tasks) = self.session_tasks.get() {
            tasks.shutdown();
        }
    }
}

impl ServerHandler for XpvMcpServer {
    fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<InitializeResult, McpError>> + Send + '_ {
        let response = self.negotiate_initialize(&request);
        context.peer.set_peer_info(request);
        self.session_tasks.get_or_init(TaskManager::new);
        std::future::ready(response)
    }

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
        tools::call_tool(request, context, &self.policy, self.tasks()).await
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
            self.tasks()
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
            self.tasks()
                .update_task(&request.task_id, request.input_responses),
        )
    }

    fn cancel_task(
        &self,
        request: CancelTaskParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<(), McpError>> + Send + '_ {
        std::future::ready(self.tasks().cancel_task(&request.task_id))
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
    let http = matches!(options, McpOptions::Http(_));
    let result = runtime.block_on(run_mcp_async(policy, options));
    if http {
        // Tokio cannot abort a running spawn_blocking closure after the HTTP drain.
        runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    }
    result
}

async fn run_mcp_async(policy: ProjectPolicy, options: McpOptions) -> Result<()> {
    let policy = Arc::new(policy);
    let tasks = Arc::new(TaskManager::new());
    let result = match options {
        McpOptions::Stdio => {
            let server = XpvMcpServer::new(policy, Arc::clone(&tasks));
            match server.serve(rmcp::transport::stdio()).await {
                Ok(running) => {
                    let _ = running.waiting().await;
                    Ok(())
                }
                Err(ServerInitializeError::ConnectionClosed(_)) => Ok(()),
                Err(err) => Err(anyhow::anyhow!(
                    "xpv-mcp: stdio initialization failed: {err}"
                )),
            }
        }
        McpOptions::Http(options) => run_http_server(policy, Arc::clone(&tasks), options).await,
    };
    tasks.shutdown();
    result
}

#[cfg(test)]
mod tool_lookup_tests {
    use super::{Arc, ProjectPolicy, ServerHandler as _, TaskManager, XpvMcpServer};
    #[test]
    fn server_handler_get_tool_boundary_table() {
        let server = XpvMcpServer::new(
            Arc::new(ProjectPolicy::ClientRoots),
            Arc::new(TaskManager::new()),
        );
        let cases = [
            ("look_inspect", true),
            ("look_compare", true),
            ("book_rule", true),
            ("starter_init", true),
            ("color_check", true),
            ("sidecar", true),
            ("", false),
            ("unknown", false),
            ("LOOK_INSPECT", false),
        ];
        for (name, expected_present) in cases {
            let got = server.get_tool(name);
            assert_eq!(
                got.is_some(),
                expected_present,
                "ServerHandler::get_tool({name:?}) presence mismatch"
            );
            if let Some(tool) = got {
                assert_eq!(
                    tool.name.as_ref(),
                    name,
                    "get_tool({name:?}) returned mismatched tool name"
                );
                assert!(
                    !tool.input_schema.contains_key("title"),
                    "get_tool({name:?}) must expose an input schema without a top-level title"
                );
            }
        }
    }
}
