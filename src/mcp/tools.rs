//! Typed MCP tools for `xpv`: visual rendering with inline PNG image content,
//! pixel comparison, 19-book catalog queries, clean starter scaffolding, WCAG/CVD
//! color-science checks, and SEP-2663 async task execution.

use std::fs;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::handler::server::tool::schema_for_input;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
    CreateTaskResult, InputRequiredResult, InputResponses, JsonObject, ListToolsResult, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::task_manager::{TaskExit, TaskManager, TaskOptions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::catalog::{BookCatalog, BookMeta, Rule, Tier};
use crate::color::{
    contrast_ratio, cvd_collisions, is_oversaturated_fill, looks_sequential, oklab_distance, oklch,
    parse_css_color,
};
use crate::compare::{CompareReport, compare_pngs};
use crate::init::{bundled_starters, find_starter, write_starter_file};
use crate::look::inspect_visual_target;
use crate::mcp::root::{ProjectPolicy, ProjectRoot, RootResolution};
use crate::report::{LookReport, LookRequest, RenderTheme, is_http_url};
use crate::sidecar::write_sidecar_file;

const MAX_INLINE_PNG_BYTES: usize = 10 * 1024 * 1024;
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
    /// Local file path (.html, .py, .tsx, .ts, .jsx, .png) inside project root, or http(s):// URL.
    target: String,
    /// Viewport size as `WIDTHxHEIGHT` (default `1280x720`).
    #[serde(default = "default_viewport")]
    viewport: String,
    /// Color theme hint (`light` or `dark`, default `light`).
    #[serde(default)]
    theme: RenderTheme,
    /// Optional output path inside project root for captured PNG screenshot.
    #[serde(default)]
    screenshot: Option<String>,
    /// Optional baseline PNG path inside project root for pixel diff.
    #[serde(default)]
    compare: Option<String>,
    /// Optional JSONL session log path inside project root for tracking before/after runs.
    #[serde(default)]
    session: Option<String>,
    /// Include 19-book judgment review checklist questions in output.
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
    "1280x720".to_string()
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
struct BookRuleInput {
    /// Exact rule id, mechanical finding id, or reference book key (e.g. `zero-baseline`, `wilke`).
    #[serde(default)]
    id: Option<String>,
    /// Case-insensitive search substring when `id` is omitted.
    #[serde(default)]
    query: Option<String>,
    /// Filter by Wilke severity tier (`wrong`, `bad`, `ugly`).
    #[serde(default)]
    tier: Option<Tier>,
    /// Filter by workflow (`charts`, `tables`, or `views`).
    #[serde(default)]
    workflow: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
struct BookRuleOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<Rule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    book: Option<BookMeta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rules: Option<Vec<Rule>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct StarterInitInput {
    /// Target language (`py` or `ts`). Omit both `lang` and `lib` to list all bundled starters.
    #[serde(default)]
    lang: Option<String>,
    /// Target library (`recharts`, `observable-plot`, `echarts`, `uplot`, `plotly`, `tanstack-table`, `ag-grid`, `altair`, `great-tables`).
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
    colors: Vec<String>,
    /// Background CSS/hex color for WCAG 2.1 contrast calculation (default `#ffffff`).
    #[serde(default = "default_bg")]
    background: String,
}

fn default_bg() -> String {
    "#ffffff".to_string()
}

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum WcagLevel {
    Fail,
    AaLargeOrUi,
    AaNormal,
    AaaNormal,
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

fn starter_annotations() -> ToolAnnotations {
    ToolAnnotations::with_title("Scaffold Visualization Starter")
        .read_only(false)
        .destructive(false)
        .idempotent(true)
        .open_world(false)
}

fn sidecar_annotations() -> ToolAnnotations {
    ToolAnnotations::with_title("Write xpd Sidecar Index")
        .read_only(false)
        .destructive(false)
        .idempotent(false)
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
                "Inspect a chart, table, HTML page, Python/TypeScript file, URL, or PNG against 19 visualization books using headless Chrome DOM/SVG/pixel checks and AST rules. Returns structured defects plus an inline PNG image block and supports SEP-2663 background tasks.",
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
                "book_rule",
                "Look up a 19-book visualization or table rule, finding id, or reference book key, or filter rules by tier, workflow, and search query.",
                input_schema::<BookRuleInput>(),
            )
            .with_title("Query 19-Book Catalog")
            .with_output_schema::<BookRuleOutput>()
            .with_annotations(closed_read_annotations("Query 19-Book Catalog")),
            Tool::new(
                "starter_init",
                "List, inspect, or scaffold a clean 19-book-compliant Python or TypeScript chart/table starter.",
                input_schema::<StarterInitInput>(),
            )
            .with_title("Scaffold Visualization Starter")
            .with_output_schema::<StarterInitOutput>()
            .with_annotations(starter_annotations()),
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
                "Write the schema_version 2 xpv sidecar index (default `.xpd/indexes/xpv.json`) so xpd `find` can search the 19-book xpv rules.",
                input_schema::<SidecarInput>(),
            )
            .with_title("Write xpd Sidecar Index")
            .with_output_schema::<SidecarOutput>()
            .with_annotations(sidecar_annotations()),
        ]
    })
}

/// Builds the full `tools/list` catalog with JSON Schema 2020-12 input and output schemas.
pub(crate) fn list_tools() -> ListToolsResult {
    let mut result = ListToolsResult::with_all_items(all_tools().to_vec());
    result.ttl_ms = Some(super::STATIC_CACHE_TTL_MS);
    result.cache_scope = Some(CacheScope::Public);
    result
}

/// Looks up one static tool definition by name for `ServerHandler::get_tool`.
pub(crate) fn get_tool(name: &str) -> Option<Tool> {
    all_tools().iter().find(|tool| tool.name == name).cloned()
}

/// Dispatches a `tools/call` request with root sandboxing, inline PNG output, and tasks.
pub(crate) async fn call_tool(
    request: CallToolRequestParams,
    context: RequestContext<RoleServer>,
    policy: &ProjectPolicy,
    tasks: &Arc<TaskManager>,
) -> Result<CallToolResponse, McpError> {
    let args = Value::Object(request.arguments.unwrap_or_default());
    let responses = request.input_responses.as_ref();

    match request.name.as_ref() {
        "book_rule" => {
            let input: BookRuleInput = parse_args(args)?;
            Ok(CallToolResponse::Complete(result_to_tool(run_book_rule(
                &input,
            ))?))
        }
        "color_check" => {
            let input: ColorCheckInput = parse_args(args)?;
            Ok(CallToolResponse::Complete(result_to_tool(
                run_color_check(&input),
            )?))
        }
        "look_inspect" => {
            let input: LookInspectInput = parse_args(args)?;
            let root = match resolve_or_return(policy, &context, responses).await? {
                RootStep::Ready(r) => r,
                RootStep::NeedInput(res) => return Ok(CallToolResponse::InputRequired(res)),
            };
            run_look_inspect(&root, input, &context, tasks).await
        }
        "look_compare" => {
            let input: LookCompareInput = parse_args(args)?;
            let root = match resolve_or_return(policy, &context, responses).await? {
                RootStep::Ready(r) => r,
                RootStep::NeedInput(res) => return Ok(CallToolResponse::InputRequired(res)),
            };
            Ok(CallToolResponse::Complete(run_look_compare(&root, &input)?))
        }
        "starter_init" => {
            let input: StarterInitInput = parse_args(args)?;
            run_starter_init(policy, input, &context, responses).await
        }
        "sidecar" => {
            let input: SidecarInput = parse_args(args)?;
            let root = match resolve_or_return(policy, &context, responses).await? {
                RootStep::Ready(r) => r,
                RootStep::NeedInput(res) => return Ok(CallToolResponse::InputRequired(res)),
            };
            Ok(CallToolResponse::Complete(result_to_tool(run_sidecar(
                &root, &input,
            ))?))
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
        schema_version: 2,
        package: "xpv".to_string(),
        entries,
        output: path.display().to_string(),
    })
}

enum RootStep {
    Ready(ProjectRoot),
    NeedInput(InputRequiredResult),
}

async fn resolve_or_return(
    policy: &ProjectPolicy,
    context: &RequestContext<RoleServer>,
    responses: Option<&InputResponses>,
) -> Result<RootStep, McpError> {
    match policy.resolve(context, responses).await {
        Ok(RootResolution::Ready(root)) => Ok(RootStep::Ready(root)),
        Ok(RootResolution::InputRequired(req)) => Ok(RootStep::NeedInput(req)),
        Err(err) => Err(McpError::invalid_params(err.to_string(), None)),
    }
}

async fn run_look_inspect(
    root: &ProjectRoot,
    input: LookInspectInput,
    context: &RequestContext<RoleServer>,
    tasks: &Arc<TaskManager>,
) -> Result<CallToolResponse, McpError> {
    let look_req = match build_look_request(root, &input) {
        Ok(req) => req,
        Err(err) => return Ok(CallToolResponse::Complete(tool_error(&err))),
    };
    let image_mode = if input.include_image {
        ImageAttachment::Inline
    } else {
        ImageAttachment::Omit
    };
    if input.background && client_supports_tasks(context) {
        let task = tasks.spawn(
            TaskOptions::new().with_status_message(format!("Inspecting `{}`", look_req.target)),
            move |task_ctx| {
                Box::pin(async move {
                    if task_ctx.is_cancel_requested() {
                        return Err(TaskExit::Cancelled);
                    }
                    let res = tokio::task::spawn_blocking(move || inspect_visual_target(&look_req))
                        .await
                        .map_err(|err| {
                            TaskExit::Error(McpError::internal_error(err.to_string(), None))
                        })?;
                    match res {
                        Ok(report) => {
                            build_look_result(&report, image_mode).map_err(TaskExit::Error)
                        }
                        Err(err) => Ok(tool_error(&err)),
                    }
                })
            },
        );
        return Ok(CallToolResponse::Task(CreateTaskResult::new(task)));
    }
    let res = tokio::task::spawn_blocking(move || inspect_visual_target(&look_req))
        .await
        .map_err(|err| McpError::internal_error(err.to_string(), None))?;
    match res {
        Ok(report) => Ok(CallToolResponse::Complete(build_look_result(
            &report, image_mode,
        )?)),
        Err(err) => Ok(CallToolResponse::Complete(tool_error(&err))),
    }
}

fn build_look_request(root: &ProjectRoot, input: &LookInspectInput) -> Result<LookRequest> {
    let target = if is_http_url(&input.target) {
        input.target.clone()
    } else {
        root.resolve_inside(&input.target)?.display().to_string()
    };
    let screenshot = input
        .screenshot
        .as_deref()
        .map(|p| root.resolve_inside(p))
        .transpose()?;
    let compare = input
        .compare
        .as_deref()
        .map(|p| root.resolve_inside(p))
        .transpose()?;
    let session = input
        .session
        .as_deref()
        .map(|p| root.resolve_inside(p))
        .transpose()?;
    Ok(LookRequest {
        target,
        viewport: input.viewport.clone(),
        theme: input.theme,
        screenshot,
        compare,
        session,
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
        && let Ok(img_block) = png_image_block(Path::new(shot))
    {
        result.content.push(img_block);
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
        if let Ok(b_img) = png_image_block(&before) {
            result.content.push(b_img);
        }
        if let Ok(a_img) = png_image_block(&after) {
            result.content.push(a_img);
        }
    }
    Ok(result)
}

fn run_book_rule(input: &BookRuleInput) -> Result<BookRuleOutput> {
    let catalog = BookCatalog::load_embedded()?;
    if let Some(id) = input.id.as_deref() {
        if let Some(rule) = catalog.find_rule(id) {
            return Ok(BookRuleOutput {
                rule: Some(rule.clone()),
                book: None,
                rules: None,
            });
        }
        if let Some(book) = catalog.books.get(id) {
            return Ok(BookRuleOutput {
                rule: None,
                book: Some(book.clone()),
                rules: None,
            });
        }
        anyhow::bail!("xpv unknown rule, finding, or book id '{id}'");
    }
    let rules = catalog
        .filter_rules(
            input.workflow.as_deref(),
            input.tier,
            input.query.as_deref(),
        )
        .into_iter()
        .cloned()
        .collect();
    Ok(BookRuleOutput {
        rule: None,
        book: None,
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
    let written_path = if let Some(raw_out) = &input.out {
        let root = match resolve_or_return(policy, context, responses).await? {
            RootStep::Ready(r) => r,
            RootStep::NeedInput(res) => return Ok(CallToolResponse::InputRequired(res)),
        };
        let target_path = match root.resolve_inside(raw_out) {
            Ok(p) => p,
            Err(err) => return Ok(CallToolResponse::Complete(tool_error(&err))),
        };
        if let Err(err) = write_starter_file(starter, &target_path) {
            return Ok(CallToolResponse::Complete(tool_error(&err)));
        }
        Some(target_path.display().to_string())
    } else {
        None
    };
    let out = StarterInitOutput {
        starters: None,
        lang: Some(starter.lang.to_string()),
        lib: Some(starter.lib.to_string()),
        summary: Some(starter.summary.to_string()),
        code: Some(starter.body.to_string()),
        written_path,
    };
    Ok(CallToolResponse::Complete(structured_ok(&out)?))
}

fn run_color_check(input: &ColorCheckInput) -> Result<ColorCheckOutput> {
    let bg = parse_css_color(&input.background).ok_or_else(|| {
        anyhow::anyhow!(
            "xpv-mcp: could not parse background color '{}'",
            input.background
        )
    })?;
    let mut parsed = Vec::with_capacity(input.colors.len());
    let mut swatches = Vec::with_capacity(input.colors.len());
    for raw in &input.colors {
        let rgb = parse_css_color(raw)
            .ok_or_else(|| anyhow::anyhow!("xpv-mcp: could not parse color '{raw}'"))?;
        let (l, c, h) = oklch(rgb);
        let ratio = contrast_ratio(rgb, bg);
        let wcag_level = if ratio >= 7.0 {
            WcagLevel::AaaNormal
        } else if ratio >= 4.5 {
            WcagLevel::AaNormal
        } else if ratio >= 3.0 {
            WcagLevel::AaLargeOrUi
        } else {
            WcagLevel::Fail
        };
        swatches.push(ColorSwatchReport {
            input: raw.clone(),
            oklch_lightness: l,
            oklch_chroma: c,
            oklch_hue_deg: h,
            oversaturated_fill: is_oversaturated_fill(rgb),
            contrast_ratio: ratio,
            wcag_level,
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

fn png_image_block(path: &Path) -> Result<ContentBlock> {
    let bytes =
        fs::read(path).with_context(|| format!("xpv-mcp: failed to read {}", path.display()))?;
    if bytes.len() > MAX_INLINE_PNG_BYTES {
        anyhow::bail!("xpv-mcp: screenshot exceeds inline limit");
    }
    Ok(ContentBlock::image(
        BASE64_STANDARD.encode(bytes),
        "image/png",
    ))
}

fn client_supports_tasks(context: &RequestContext<RoleServer>) -> bool {
    context
        .client_capabilities()
        .is_some_and(|caps| caps.supports_tasks())
}

fn parse_args<T: serde::de::DeserializeOwned>(args: Value) -> Result<T, McpError> {
    serde_json::from_value(args)
        .map_err(|err| McpError::invalid_params(format!("xpv-mcp: validation error: {err}"), None))
}

fn structured_ok<T: Serialize>(value: &T) -> Result<CallToolResult, McpError> {
    let json_val = serde_json::to_value(value)
        .map_err(|err| McpError::internal_error(err.to_string(), None))?;
    Ok(CallToolResult::structured(json_val))
}

fn tool_error(err: &anyhow::Error) -> CallToolResult {
    CallToolResult::structured_error(json!({ "error": err.to_string() }))
}

fn result_to_tool<T: Serialize>(res: Result<T>) -> Result<CallToolResult, McpError> {
    match res {
        Ok(val) => structured_ok(&val),
        Err(err) => Ok(tool_error(&err)),
    }
}
