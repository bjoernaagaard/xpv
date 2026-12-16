//! Typed MCP tools for `xpv`: visual rendering with inline PNG image content,
//! pixel comparison, v2 rule catalog queries, clean starter scaffolding, WCAG/CVD
//! color-science checks, and SEP-2663 async task execution.

use std::path::Path;
use std::sync::{Arc, LazyLock, OnceLock};

use anyhow::{Context as _, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::handler::server::tool::{parse_json_object, schema_for_input};
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    CreateTaskResult, InputResponses, JsonObject, ListToolsResult, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::task_manager::{TaskExit, TaskManager, TaskOptions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::Semaphore;

use super::{internal_error, invalid_params, mcp_message, starter_library_description};
use crate::catalog::{
    Profile, ProfileSelection, Rule, RuleCatalog, RuleFilter, RuleMode, Severity,
};
use crate::color::{
    WcagLevel, contrast_ratio, cvd_collisions, is_oversaturated_fill, looks_sequential,
    oklab_distance, oklch, parse_css_color,
};
use crate::compare::{CompareReport, compare_pngs};
use crate::init::{bundled_starters, find_starter, write_starter_file};
use crate::ir::DEFAULT_VIEWPORT;
use crate::look::inspect_visual_target;
use crate::mcp::root::{ProjectPolicy, ProjectRoot, RootResolution};
use crate::report::{LookReport, LookRequest, RenderTheme};
use crate::sidecar::{SIDECAR_PACKAGE, SIDECAR_SCHEMA_VERSION, write_sidecar_file};
use crate::target_io::{SUPPORTED_TARGETS_HINT, is_http_url, read_inline_image};

static RENDER_SLOTS: LazyLock<Semaphore> = LazyLock::new(|| {
    Semaphore::new(
        std::thread::available_parallelism()
            .map_or(2, usize::from)
            .min(4),
    )
});

const MAX_COLOR_CHECK_COLORS: usize = 256;
const MAX_COLOR_STR_LEN: usize = 128;

const MAX_INLINE_PNG_BYTES: u64 = 10 * 1024 * 1024;
const DEFAULT_SIDECAR: &str = ".xpd/indexes/xpv.json";

#[derive(Debug, Deserialize, JsonSchema)]
struct SidecarInput {
    /// Output path inside the project root (default `.xpd/indexes/xpv.json`, which xpd `find` auto-discovers).
    #[serde(default)]
    out: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct SidecarOutput {
    /// Sidecar index schema version (always 2).
    schema_version: u32,
    /// Indexed package name (`xpv`).
    package: String,
    /// Number of index entries written.
    entries: usize,
    /// Absolute path of the written sidecar JSON file.
    output: String,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "MCP JSON tool input flags match xpv look CLI switches plus image/task controls"
)]
#[derive(Debug, Deserialize, JsonSchema)]
struct LookInspectInput {
    #[schemars(description = SUPPORTED_TARGETS_HINT)]
    target: String,
    /// Viewport size as `WIDTHxHEIGHT`.
    #[serde(default = "default_viewport")]
    viewport: String,
    /// Color theme hint (`light` or `dark`, default `light`).
    #[serde(default)]
    theme: RenderTheme,
    /// Surface profile (`auto`, `dashboard`, `publication`, or `table`, default `auto`).
    #[serde(default)]
    profile: ProfileSelection,
    /// Optional output path inside project root for captured PNG screenshot.
    #[serde(default)]
    screenshot: Option<String>,
    /// Optional baseline PNG path inside project root for pixel diff.
    #[serde(default)]
    compare: Option<String>,
    /// Optional JSONL session log path inside project root for tracking before/after runs.
    #[serde(default)]
    session: Option<String>,
    /// Include profile-scoped review checklist rules in output.
    #[serde(default)]
    checklist: bool,
    /// Skip headless Chrome rendering and run Python/TS static AST checks only.
    #[serde(default)]
    static_only: bool,
    /// Return the captured PNG inline as a base64 MCP image content block (default true).
    #[serde(default = "default_true")]
    include_image: bool,
    /// When true and client supports SEP-2663 tasks, run asynchronously and return a task handle.
    #[serde(default)]
    background: bool,
}

fn default_viewport() -> String {
    DEFAULT_VIEWPORT.to_string()
}

const fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
struct LookCompareInput {
    /// Path to baseline PNG inside project root.
    before: String,
    /// Path to updated PNG inside project root.
    after: String,
    /// When true, also return `before` and `after` PNGs inline as MCP image content blocks.
    #[serde(default)]
    include_images: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct RuleLookupInput {
    /// Exact rule id (e.g. `non-zero-baseline`, `low-contrast`).
    #[serde(default)]
    id: Option<String>,
    /// Case-insensitive search substring when `id` is omitted.
    #[serde(default)]
    query: Option<String>,
    /// Filter by severity (`error`, `warning`, `style`).
    #[serde(default)]
    severity: Option<Severity>,
    /// Filter by surface profile (`dashboard`, `publication`, or `table`).
    #[serde(default)]
    profile: Option<Profile>,
    /// Filter by group id (e.g. `scale-integrity`, `typography-layout`).
    #[serde(default)]
    group: Option<String>,
    /// Filter by rule mode (`mechanical`, `hybrid`, or `checklist`).
    #[serde(default)]
    mode: Option<RuleMode>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct RuleLookupOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<Rule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rules: Option<Vec<Rule>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct StarterInitInput {
    /// Target language (`py` or `ts`). Omit both `lang` and `lib` to list all bundled starters.
    #[serde(default)]
    lang: Option<String>,
    #[schemars(description = starter_library_description())]
    #[serde(default)]
    lib: Option<String>,
    /// Optional output file path inside project root; returns source text without writing when omitted.
    #[serde(default)]
    out: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct StarterMeta {
    lang: String,
    lib: String,
    summary: String,
}

#[derive(Debug, Serialize, JsonSchema)]
struct StarterInitOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    starters: Option<Vec<StarterMeta>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lib: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    written_path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ColorCheckInput {
    /// CSS/hex/rgb/hsl colors to evaluate (e.g. `["#0072B2", "#D55E00", "#009E73"]`).
    #[schemars(length(max = MAX_COLOR_CHECK_COLORS), inner(length(max = MAX_COLOR_STR_LEN)))]
    colors: Vec<String>,
    /// Background CSS/hex color for WCAG 2.1 contrast calculation (default `#ffffff`).
    #[serde(default = "default_bg")]
    #[schemars(length(max = MAX_COLOR_STR_LEN))]
    background: String,
}

fn default_bg() -> String {
    "#ffffff".to_string()
}

#[derive(Debug, Serialize, JsonSchema)]
struct ColorSwatchReport {
    input: String,
    oklch_lightness: f64,
    oklch_chroma: f64,
    oklch_hue_deg: f64,
    oversaturated_fill: bool,
    contrast_ratio: f64,
    wcag_level: WcagLevel,
}

#[derive(Debug, Serialize, JsonSchema)]
struct ColorPairReport {
    color_a: String,
    color_b: String,
    oklab_distance: f64,
    cvd_collisions: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct ColorCheckOutput {
    background: String,
    looks_sequential: bool,
    swatches: Vec<ColorSwatchReport>,
    pairs: Vec<ColorPairReport>,
    collision_count: usize,
}

fn closed_read_annotations(title: &str) -> ToolAnnotations {
    ToolAnnotations::with_title(title)
        .read_only(true)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

fn look_annotations() -> ToolAnnotations {
    ToolAnnotations::with_title("Inspect Visual Target")
        .read_only(false)
        .destructive(false)
        .idempotent(true)
        .open_world(true)
}

fn file_write_annotations(title: &str) -> ToolAnnotations {
    ToolAnnotations::with_title(title)
        .read_only(false)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

fn input_schema<T: JsonSchema + 'static>() -> Arc<JsonObject> {
    match schema_for_input::<T>() {
        Ok(schema) => schema,
        Err(err) => panic!("invalid MCP tool input schema: {err}"),
    }
}

fn all_tools() -> &'static [Tool] {
    static TOOLS: OnceLock<Vec<Tool>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        vec![
            Tool::new(
                "look_inspect",
                "Inspect a chart, table, HTML page, Python/TypeScript file, URL, or PNG against xpv's surface-aware v2 ruleset (`auto`, `dashboard`, `publication`, `table`) using headless Chrome DOM/SVG/pixel checks and AST rules. Returns structured defects plus an inline PNG image block and supports SEP-2663 background tasks.",
                input_schema::<LookInspectInput>(),
            )
            .with_title("Inspect Visual Target")
            .with_output_schema::<LookReport>()
            .with_annotations(look_annotations()),
            Tool::new(
                "look_compare",
                "Compare two PNG screenshots pixel-by-pixel and return changed pixel ratio, mean diff, and optional inline images.",
                input_schema::<LookCompareInput>(),
            )
            .with_title("Compare Screenshots")
            .with_output_schema::<CompareReport>()
            .with_annotations(closed_read_annotations("Compare Screenshots")),
            Tool::new(
                "rule_lookup",
                "Look up an original xpv v2 visualization or table rule by id, or filter rules by severity, profile, group, mode, and search query.",
                input_schema::<RuleLookupInput>(),
            )
            .with_title("Query xpv v2 Ruleset")
            .with_output_schema::<RuleLookupOutput>()
            .with_annotations(closed_read_annotations("Query xpv v2 Ruleset")),
            Tool::new(
                "starter_init",
                "List, inspect, or scaffold a clean, zero-defect Python or TypeScript chart/table starter.",
                input_schema::<StarterInitInput>(),
            )
            .with_title("Scaffold Visualization Starter")
            .with_output_schema::<StarterInitOutput>()
            .with_annotations(file_write_annotations("Scaffold Visualization Starter")),
            Tool::new(
                "color_check",
                "Evaluate CSS/hex chart colors for WCAG 2.1 contrast, OKLCH saturation, pairwise OKLab distance, and Machado (2009) deuteranomaly/protanomaly/tritanomaly CVD collisions.",
                input_schema::<ColorCheckInput>(),
            )
            .with_title("Check Palette Contrast & CVD")
            .with_output_schema::<ColorCheckOutput>()
            .with_annotations(closed_read_annotations("Check Palette Contrast & CVD")),
            Tool::new(
                "sidecar",
                "Write the schema_version 2 xpv sidecar index (default `.xpd/indexes/xpv.json`) so xpd `find` can search xpv v2 rules.",
                input_schema::<SidecarInput>(),
            )
            .with_title("Write xpd Sidecar Index")
            .with_output_schema::<SidecarOutput>()
            .with_annotations(file_write_annotations("Write xpd Sidecar Index")),
        ]
    })
}

/// Builds the full `tools/list` catalog with JSON Schema 2020-12 input and output schemas.
pub(super) fn list_tools() -> ListToolsResult {
    let mut result = ListToolsResult::with_all_items(all_tools().to_vec());
    result.ttl_ms = Some(super::STATIC_CACHE_TTL_MS);
    result.cache_scope = Some(CacheScope::Public);
    result
}

/// Looks up one static tool definition by name for `ServerHandler::get_tool`.
pub(super) fn get_tool(name: &str) -> Option<Tool> {
    all_tools().iter().find(|tool| tool.name == name).cloned()
}

/// Dispatches a `tools/call` request with root sandboxing, inline PNG output, and tasks.
pub(super) async fn call_tool(
    request: CallToolRequestParams,
    context: RequestContext<RoleServer>,
    policy: &ProjectPolicy,
    tasks: &TaskManager,
) -> Result<CallToolResponse, McpError> {
    let args = request.arguments.unwrap_or_default();
    let responses = request.input_responses.as_ref();

    match request.name.as_ref() {
        "rule_lookup" => {
            let input: RuleLookupInput = parse_args(args)?;
            result_to_tool(run_rule_lookup(&input)).map(CallToolResponse::Complete)
        }
        "color_check" => {
            let input: ColorCheckInput = parse_args(args)?;
            blocking_tool(move || result_to_tool(run_color_check(&input)))
                .await
                .map(CallToolResponse::Complete)
        }
        "look_inspect" => {
            let input: LookInspectInput = parse_args(args)?;
            run_look_inspect(policy, input, &context, responses, tasks).await
        }
        "look_compare" => {
            let input: LookCompareInput = parse_args(args)?;
            run_file_tool(policy, &context, responses, move |root| {
                run_look_compare(root, &input)
            })
            .await
        }
        "starter_init" => {
            let input: StarterInitInput = parse_args(args)?;
            run_starter_init(policy, input, &context, responses).await
        }
        "sidecar" => {
            let input: SidecarInput = parse_args(args)?;
            run_file_tool(policy, &context, responses, move |root| {
                result_to_tool(run_sidecar(root, &input))
            })
            .await
        }
        other => Err(McpError::new(
            rmcp::model::ErrorCode::METHOD_NOT_FOUND,
            format!("xpv-mcp: unknown tool '{other}'"),
            None,
        )),
    }
}

fn run_sidecar(root: &ProjectRoot, input: &SidecarInput) -> Result<SidecarOutput> {
    let path = root.resolve_inside(input.out.as_deref().unwrap_or(DEFAULT_SIDECAR))?;
    let entries = write_sidecar_file(&path)?;
    Ok(SidecarOutput {
        schema_version: SIDECAR_SCHEMA_VERSION,
        package: SIDECAR_PACKAGE.to_owned(),
        entries,
        output: path.display().to_string(),
    })
}

async fn run_file_tool(
    policy: &ProjectPolicy,
    context: &RequestContext<RoleServer>,
    responses: Option<&InputResponses>,
    operation: impl FnOnce(&ProjectRoot) -> Result<CallToolResult, McpError> + Send + 'static,
) -> Result<CallToolResponse, McpError> {
    match policy
        .resolve(context, responses)
        .await
        .map_err(invalid_params)?
    {
        RootResolution::InputRequired(res) => Ok(CallToolResponse::InputRequired(res)),
        RootResolution::Ready(root) => blocking_tool(move || operation(&root))
            .await
            .map(CallToolResponse::Complete),
    }
}

async fn blocking_tool(
    operation: impl FnOnce() -> Result<CallToolResult, McpError> + Send + 'static,
) -> Result<CallToolResult, McpError> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(internal_error)?
}

async fn run_look_inspect(
    policy: &ProjectPolicy,
    input: LookInspectInput,
    context: &RequestContext<RoleServer>,
    responses: Option<&InputResponses>,
    tasks: &TaskManager,
) -> Result<CallToolResponse, McpError> {
    let background = input.background && client_supports_tasks(context);
    let image_mode = if input.include_image {
        ImageAttachment::Inline
    } else {
        ImageAttachment::Omit
    };
    let look_req = if is_http_url(&input.target)
        && input.screenshot.is_none()
        && input.compare.is_none()
        && input.session.is_none()
    {
        build_look_request(None, input)
    } else {
        let root = match policy
            .resolve(context, responses)
            .await
            .map_err(invalid_params)?
        {
            RootResolution::Ready(root) => root,
            RootResolution::InputRequired(res) => return Ok(CallToolResponse::InputRequired(res)),
        };
        tokio::task::spawn_blocking(move || build_look_request(Some(&root), input))
            .await
            .map_err(internal_error)?
    };
    let look_req = match look_req {
        Ok(req) => req,
        Err(err) => return Ok(CallToolResponse::Complete(tool_error(&err))),
    };
    if background {
        let task = tasks.spawn(
            TaskOptions::new().with_status_message(format!("Inspecting `{}`", look_req.target)),
            move |task_ctx| {
                Box::pin(async move {
                    if task_ctx.is_cancel_requested() {
                        return Err(TaskExit::Cancelled);
                    }
                    inspect_for_mcp(look_req, image_mode)
                        .await
                        .map_err(TaskExit::Error)
                })
            },
        );
        return Ok(CallToolResponse::Task(CreateTaskResult::new(task)));
    }
    inspect_for_mcp(look_req, image_mode)
        .await
        .map(CallToolResponse::Complete)
}

async fn inspect_for_mcp(
    request: LookRequest,
    image: ImageAttachment,
) -> Result<CallToolResult, McpError> {
    let permit = if request.static_only {
        None
    } else {
        Some(RENDER_SLOTS.acquire().await.map_err(internal_error)?)
    };
    blocking_tool(move || {
        // Keep the slot until the blocking work ends, even if the caller disconnects.
        let _permit = permit;
        match inspect_visual_target(request) {
            Ok(report) => build_look_result(&report, image),
            Err(err) => Ok(tool_error(&err)),
        }
    })
    .await
}

fn build_look_request(root: Option<&ProjectRoot>, input: LookInspectInput) -> Result<LookRequest> {
    let resolve = |raw: &str| {
        root.context("xpv-mcp: local path requires a project root")?
            .resolve_inside(raw)
    };
    let target = if is_http_url(&input.target) {
        input.target
    } else {
        resolve(&input.target)?
            .into_os_string()
            .into_string()
            .map_err(|_| anyhow::anyhow!("xpv-mcp: target path is not valid UTF-8"))?
    };
    Ok(LookRequest {
        target,
        viewport: input.viewport.parse()?,
        theme: input.theme,
        profile: input.profile,
        screenshot: input.screenshot.as_deref().map(resolve).transpose()?,
        compare: input.compare.as_deref().map(resolve).transpose()?,
        session: input.session.as_deref().map(resolve).transpose()?,
        checklist: input.checklist,
        static_only: input.static_only,
    })
}

#[derive(Clone, Copy)]
enum ImageAttachment {
    Inline,
    Omit,
}

fn build_look_result(
    report: &LookReport,
    mode: ImageAttachment,
) -> Result<CallToolResult, McpError> {
    let mut result = structured_ok(report)?;
    if matches!(mode, ImageAttachment::Inline)
        && let Some(shot) = &report.screenshot_path
    {
        result.content.push(png_image_block(Path::new(shot)));
    }
    Ok(result)
}

fn run_look_compare(
    root: &ProjectRoot,
    input: &LookCompareInput,
) -> Result<CallToolResult, McpError> {
    let before = match root.resolve_inside(&input.before) {
        Ok(p) => p,
        Err(err) => return Ok(tool_error(&err)),
    };
    let after = match root.resolve_inside(&input.after) {
        Ok(p) => p,
        Err(err) => return Ok(tool_error(&err)),
    };
    let report = match compare_pngs(&before, &after) {
        Ok(r) => r,
        Err(err) => return Ok(tool_error(&err)),
    };
    let mut result = structured_ok(&report)?;
    if input.include_images {
        result.content.push(png_image_block(&before));
        result.content.push(png_image_block(&after));
    }
    Ok(result)
}

fn run_rule_lookup(input: &RuleLookupInput) -> Result<RuleLookupOutput> {
    let catalog = RuleCatalog::load_embedded()?;
    if let Some(id) = input.id.as_deref() {
        if let Some(rule) = catalog.find_rule(id) {
            return Ok(RuleLookupOutput {
                rule: Some(rule.clone()),
                rules: None,
            });
        }
        anyhow::bail!("xpv-mcp: unknown rule id '{id}'");
    }
    let rules = catalog
        .filter_rules(RuleFilter {
            profile: input.profile,
            severity: input.severity,
            group: input.group.as_deref(),
            mode: input.mode,
            query: input.query.as_deref(),
        })
        .into_iter()
        .cloned()
        .collect();
    Ok(RuleLookupOutput {
        rule: None,
        rules: Some(rules),
    })
}

async fn run_starter_init(
    policy: &ProjectPolicy,
    input: StarterInitInput,
    context: &RequestContext<RoleServer>,
    responses: Option<&InputResponses>,
) -> Result<CallToolResponse, McpError> {
    if input.lang.is_none() && input.lib.is_none() {
        let starters = bundled_starters()
            .iter()
            .map(|s| StarterMeta {
                lang: s.lang.to_string(),
                lib: s.lib.to_string(),
                summary: s.summary.to_string(),
            })
            .collect();
        let out = StarterInitOutput {
            starters: Some(starters),
            lang: None,
            lib: None,
            summary: None,
            code: None,
            written_path: None,
        };
        return Ok(CallToolResponse::Complete(structured_ok(&out)?));
    }
    let starter = match find_starter(input.lang.as_deref(), input.lib.as_deref()) {
        Ok(s) => s,
        Err(err) => return Ok(CallToolResponse::Complete(tool_error(&err))),
    };
    let mut out = StarterInitOutput {
        starters: None,
        lang: Some(starter.lang.to_string()),
        lib: Some(starter.lib.to_string()),
        summary: Some(starter.summary.to_string()),
        code: Some(starter.body.to_string()),
        written_path: None,
    };
    let Some(raw) = input.out else {
        return structured_ok(&out).map(CallToolResponse::Complete);
    };
    run_file_tool(policy, context, responses, move |root| {
        result_to_tool(root.resolve_inside(&raw).and_then(|path| {
            write_starter_file(starter, &path)?;
            out.written_path = Some(path.display().to_string());
            Ok(out)
        }))
    })
    .await
}

fn run_color_check(input: &ColorCheckInput) -> Result<ColorCheckOutput> {
    if input.colors.len() > MAX_COLOR_CHECK_COLORS {
        anyhow::bail!("xpv-mcp: color_check accepts at most {MAX_COLOR_CHECK_COLORS} colors");
    }
    if input.background.len() > MAX_COLOR_STR_LEN {
        anyhow::bail!("xpv-mcp: color_check background exceeds {MAX_COLOR_STR_LEN} bytes");
    }
    let bg = parse_css_color(&input.background).ok_or_else(|| {
        anyhow::anyhow!(
            "xpv-mcp: could not parse background color '{}'",
            input.background
        )
    })?;
    let mut parsed = Vec::with_capacity(input.colors.len());
    let mut swatches = Vec::with_capacity(input.colors.len());
    for raw in &input.colors {
        if raw.len() > MAX_COLOR_STR_LEN {
            anyhow::bail!("xpv-mcp: color string exceeds {MAX_COLOR_STR_LEN} bytes");
        }
        let rgb = parse_css_color(raw)
            .ok_or_else(|| anyhow::anyhow!("xpv-mcp: could not parse color '{raw}'"))?;
        let (l, c, h) = oklch(rgb);
        let ratio = contrast_ratio(rgb, bg);
        swatches.push(ColorSwatchReport {
            input: raw.clone(),
            oklch_lightness: l,
            oklch_chroma: c,
            oklch_hue_deg: h,
            oversaturated_fill: is_oversaturated_fill(rgb),
            contrast_ratio: ratio,
            wcag_level: WcagLevel::for_ratio(ratio),
        });
        parsed.push((raw.as_str(), rgb));
    }
    let mut pairs = Vec::new();
    let mut collision_count = 0usize;
    for (idx, &(name_a, rgb_a)) in parsed.iter().enumerate() {
        for &(name_b, rgb_b) in parsed.iter().skip(idx + 1) {
            let collisions: Vec<String> = cvd_collisions(rgb_a, rgb_b)
                .into_iter()
                .map(|k| k.to_string())
                .collect();
            if !collisions.is_empty() {
                collision_count += 1;
            }
            pairs.push(ColorPairReport {
                color_a: name_a.to_string(),
                color_b: name_b.to_string(),
                oklab_distance: oklab_distance(rgb_a, rgb_b),
                cvd_collisions: collisions,
            });
        }
    }
    let rgbs: Vec<_> = parsed.iter().map(|&(_, rgb)| rgb).collect();
    Ok(ColorCheckOutput {
        background: input.background.clone(),
        looks_sequential: looks_sequential(&rgbs),
        swatches,
        pairs,
        collision_count,
    })
}

fn png_image_block(path: &Path) -> ContentBlock {
    match read_inline_image(path, MAX_INLINE_PNG_BYTES)
        .and_then(|bytes| bytes.context("screenshot exceeds inline limit"))
    {
        Ok(bytes) => ContentBlock::image(BASE64_STANDARD.encode(bytes), "image/png"),
        Err(err) => ContentBlock::text(format!("xpv-mcp: screenshot not inlined: {err}")),
    }
}

fn client_supports_tasks(context: &RequestContext<RoleServer>) -> bool {
    context
        .client_capabilities()
        .is_some_and(|caps| caps.supports_tasks())
}

fn parse_args<T: serde::de::DeserializeOwned>(args: JsonObject) -> Result<T, McpError> {
    parse_json_object(args).map_err(|err| invalid_params(err.message))
}

fn structured_ok<T: Serialize>(value: &T) -> Result<CallToolResult, McpError> {
    let json_val = serde_json::to_value(value).map_err(internal_error)?;
    Ok(CallToolResult::structured(json_val))
}

fn tool_error(err: &anyhow::Error) -> CallToolResult {
    CallToolResult::structured_error(json!({ "error": mcp_message(err) }))
}

fn result_to_tool<T: Serialize>(res: Result<T>) -> Result<CallToolResult, McpError> {
    match res {
        Ok(val) => structured_ok(&val),
        Err(err) => Ok(tool_error(&err)),
    }
}

#[cfg(test)]
mod tests {
    use super::{ColorCheckInput, default_bg, run_color_check};

    #[test]
    fn color_check_size_boundaries() {
        for (size, accepted) in [(0, true), (1, true), (256, true), (257, false)] {
            let input = ColorCheckInput {
                colors: vec!["#123".to_owned(); size],
                background: default_bg(),
            };
            let result = run_color_check(&input);
            assert_eq!(result.is_ok(), accepted, "{size} colors");
            if let Ok(report) = result {
                assert_eq!(
                    report.pairs.len(),
                    size * size.saturating_sub(1) / 2,
                    "{size} colors"
                );
            }
        }
        let padded = format!("{}#123", " ".repeat(super::MAX_COLOR_STR_LEN - 3));
        assert!(
            run_color_check(&ColorCheckInput {
                colors: vec![padded],
                background: default_bg(),
            })
            .is_err(),
            "color strings longer than MAX_COLOR_STR_LEN must be rejected"
        );
    }
}
