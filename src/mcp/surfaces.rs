//! MCP resources, resource templates, embedded SEP-2640 skills, prompts, and
//! argument completions for `xpv`.

use rmcp::ErrorData as McpError;
use rmcp::model::{
    Annotations, CacheScope, CompleteRequestParams, CompleteResult, CompletionInfo,
    GetPromptRequestParams, GetPromptResult, GetSkillResult, ListPromptsResult,
    ListResourceTemplatesResult, ListResourcesResult, ListSkillsResult, Prompt, PromptArgument,
    PromptMessage, ReadResourceResult, Reference, Resource, ResourceContents, ResourceTemplate,
    Role, Skill, SkillFrontmatter, SkillResource, SkillResources,
};
use serde::Serialize;

use crate::catalog::BookCatalog;
use crate::init::{bundled_starters, find_starter};

pub(crate) const SKILL_URI: &str = "skill://xpv/SKILL.md";
const SKILL_MD: &str = include_str!("../../skills/xpv/SKILL.md");
const STATIC_CACHE_TTL_MS: u64 = 3_600_000;

const VERSION_URI: &str = "xpv://version";
const BOOKS_URI: &str = "xpv://books";
const BOOK_TEMPLATE: &str = "xpv://books/{book}";
const RULES_URI: &str = "xpv://rules";
const RULE_TEMPLATE: &str = "xpv://rules/{id}";
const CONFLICTS_URI: &str = "xpv://conflicts";
const STARTERS_URI: &str = "xpv://starters";
const STARTER_TEMPLATE: &str = "xpv://starters/{lang}/{lib}";

#[derive(Debug, Serialize)]
struct StarterSummary {
    lang: &'static str,
    lib: &'static str,
    summary: &'static str,
    uri: String,
}

fn assistant_annotations(priority: f32) -> Annotations {
    Annotations::default()
        .with_priority(priority)
        .with_audience(vec![Role::Assistant])
}

/// Builds the embedded SEP-2640 skill descriptor for `xpv`.
pub(crate) fn embedded_skill() -> Skill {
    let description = "Inspect, compare, and fix charts, tables, and visual dashboards with \
        xpv's headless Chrome renderer, WCAG/CVD color probe, Python/TypeScript AST checks, \
        and 19-book visualization catalog.";
    let frontmatter = SkillFrontmatter::new("xpv", description);
    let manifest = SkillResource::from_bytes(SKILL_URI, SKILL_MD.as_bytes());
    Skill::new(
        SKILL_URI,
        frontmatter,
        SkillResources::Files(vec![manifest]),
    )
}

/// Handles SEP-2640 `skills/list`.
pub(crate) fn list_skills() -> ListSkillsResult {
    let mut result = ListSkillsResult::with_all_items(vec![embedded_skill()]);
    result.ttl_ms = Some(STATIC_CACHE_TTL_MS);
    result.cache_scope = Some(CacheScope::Public);
    result
}

/// Handles SEP-2640 `skills/get`.
pub(crate) fn get_skill(uri: &str) -> Result<GetSkillResult, McpError> {
    if uri != SKILL_URI {
        return Err(McpError::invalid_params(
            format!("xpv-mcp: unknown skill URI '{uri}' (expected '{SKILL_URI}')"),
            None,
        ));
    }
    Ok(GetSkillResult::new(embedded_skill())
        .with_ttl_ms(STATIC_CACHE_TTL_MS)
        .with_cache_scope(CacheScope::Public))
}

/// Lists static MCP resources (including the embedded skill resource).
pub(crate) fn list_resources() -> ListResourcesResult {
    let resources = vec![
        Resource::new(VERSION_URI, "version")
            .with_title("xpv Version")
            .with_description("Version of the running xpv binary.")
            .with_mime_type("text/plain")
            .with_annotations(
                Annotations::default()
                    .with_priority(0.2)
                    .with_audience(vec![Role::User, Role::Assistant]),
            ),
        Resource::new(BOOKS_URI, "books")
            .with_title("19 Reference Books")
            .with_description(
                "Bibliographic metadata for all 19 embedded visualization and typography books.",
            )
            .with_mime_type("application/json")
            .with_annotations(assistant_annotations(0.7)),
        Resource::new(RULES_URI, "rules")
            .with_title("19-Book Presentation Rules")
            .with_description(
                "Every embedded rule, Wilke tier, principle, and verbatim page citation.",
            )
            .with_mime_type("application/json")
            .with_annotations(assistant_annotations(0.8)),
        Resource::new(CONFLICTS_URI, "conflicts")
            .with_title("Book Conflicts & Defaults")
            .with_description(
                "Documented disagreements across the 19 reference books and xpv's chosen defaults.",
            )
            .with_mime_type("application/json")
            .with_annotations(assistant_annotations(0.7)),
        Resource::new(STARTERS_URI, "starters")
            .with_title("Bundled Chart & Table Starters")
            .with_description(
                "Index of clean, zero-defect Python and TypeScript visualization starters.",
            )
            .with_mime_type("application/json")
            .with_annotations(assistant_annotations(0.8)),
        Resource::new(SKILL_URI, "xpv-skill")
            .with_title("xpv Agent Skill")
            .with_description("Visual inspection workflow instructions for xpv (SEP-2640).")
            .with_mime_type("text/markdown")
            .with_size(u64::try_from(SKILL_MD.len()).unwrap_or(0))
            .with_annotations(assistant_annotations(0.9)),
    ];
    let mut result = ListResourcesResult::with_all_items(resources);
    result.ttl_ms = Some(STATIC_CACHE_TTL_MS);
    result.cache_scope = Some(CacheScope::Public);
    result
}

/// Lists parameterized MCP resource templates.
pub(crate) fn list_resource_templates() -> ListResourceTemplatesResult {
    let templates = vec![
        ResourceTemplate::new(BOOK_TEMPLATE, "book-meta")
            .with_title("Reference Book Entry")
            .with_description("Metadata for one book key (e.g. xpv://books/wilke).")
            .with_mime_type("application/json")
            .with_annotations(assistant_annotations(0.7)),
        ResourceTemplate::new(RULE_TEMPLATE, "rule-detail")
            .with_title("19-Book Rule or Finding Citation")
            .with_description(
                "Full rule principle, look criteria, and verbatim quotes by rule or finding id (e.g. xpv://rules/zero-baseline).",
            )
            .with_mime_type("application/json")
            .with_annotations(assistant_annotations(0.9)),
        ResourceTemplate::new(STARTER_TEMPLATE, "starter-source")
            .with_title("Library Starter Source")
            .with_description(
                "Clean starter source code for a language and library (e.g. xpv://starters/ts/recharts or xpv://starters/py/plotly).",
            )
            .with_mime_type("text/plain")
            .with_annotations(assistant_annotations(0.8)),
    ];
    let mut result = ListResourceTemplatesResult::with_all_items(templates);
    result.ttl_ms = Some(STATIC_CACHE_TTL_MS);
    result.cache_scope = Some(CacheScope::Public);
    result
}

/// Reads any static resource, embedded skill, or template-matched URI.
pub(crate) fn read_resource(uri: &str) -> Result<ReadResourceResult, McpError> {
    match uri {
        VERSION_URI => Ok(text_resource(
            uri,
            "text/plain",
            env!("CARGO_PKG_VERSION").to_string(),
        )),
        SKILL_URI => Ok(text_resource(uri, "text/markdown", SKILL_MD.to_string())),
        BOOKS_URI => Ok(text_resource(
            uri,
            "application/json",
            to_json(&load_catalog()?.books)?,
        )),
        RULES_URI => Ok(text_resource(
            uri,
            "application/json",
            to_json(&load_catalog()?.rules)?,
        )),
        CONFLICTS_URI => Ok(text_resource(
            uri,
            "application/json",
            to_json(&load_catalog()?.conflicts)?,
        )),
        STARTERS_URI => {
            let items: Vec<StarterSummary> = bundled_starters()
                .iter()
                .map(|s| StarterSummary {
                    lang: s.lang,
                    lib: s.lib,
                    summary: s.summary,
                    uri: format!("xpv://starters/{}/{}", s.lang, s.lib),
                })
                .collect();
            Ok(text_resource(uri, "application/json", to_json(&items)?))
        }
        other => read_templated_resource(other),
    }
}

fn read_templated_resource(uri: &str) -> Result<ReadResourceResult, McpError> {
    if let Some(book_key) = uri.strip_prefix("xpv://books/") {
        let catalog = load_catalog()?;
        let book = catalog.books.get(book_key).ok_or_else(|| {
            McpError::resource_not_found(format!("xpv-mcp: unknown book '{book_key}'"), None)
        })?;
        return Ok(text_resource(uri, "application/json", to_json(book)?));
    }
    if let Some(id) = uri.strip_prefix("xpv://rules/") {
        let catalog = load_catalog()?;
        let rule = catalog.find_rule(id).ok_or_else(|| {
            McpError::resource_not_found(format!("xpv-mcp: unknown rule or finding '{id}'"), None)
        })?;
        return Ok(text_resource(uri, "application/json", to_json(rule)?));
    }
    if let Some(rest) = uri.strip_prefix("xpv://starters/") {
        let Some((lang, lib)) = rest.split_once('/') else {
            return Err(McpError::resource_not_found(
                format!(
                    "xpv-mcp: invalid starter URI '{uri}' (expected xpv://starters/<lang>/<lib>)"
                ),
                None,
            ));
        };
        let starter = find_starter(Some(lang), Some(lib))
            .map_err(|err| McpError::resource_not_found(err.to_string(), None))?;
        return Ok(text_resource(uri, "text/plain", starter.body.to_string()));
    }
    Err(McpError::resource_not_found(
        format!("xpv-mcp: unknown resource URI '{uri}'"),
        None,
    ))
}

/// Lists all visual-inspection prompts exposed by `xpv`.
pub(crate) fn list_prompts() -> ListPromptsResult {
    let prompts = vec![
        Prompt::new(
            "inspect_visual",
            Some("Render a chart, table, or view, review the inline PNG and defects, and report issues worst-first."),
            Some(vec![
                PromptArgument::new("target")
                    .with_title("Visual Target")
                    .with_description("Local file (.html, .py, .tsx, .ts, .png) or http(s):// URL.")
                    .with_required(true),
                PromptArgument::new("viewport")
                    .with_title("Viewport")
                    .with_description("WIDTHxHEIGHT viewport (default 1280x720).")
                    .with_required(false),
                PromptArgument::new("theme")
                    .with_title("Theme")
                    .with_description("`light` or `dark` (default `light`).")
                    .with_required(false),
            ]),
        )
        .with_title("Inspect Visual Target"),
        Prompt::new(
            "fix_visual_defects",
            Some("Iteratively fix wrong -> bad -> ugly visualization defects and prove visual improvement with pixel diff."),
            Some(vec![
                PromptArgument::new("target")
                    .with_title("Visual Target")
                    .with_description("Chart or table source file to inspect and fix.")
                    .with_required(true),
                PromptArgument::new("baseline")
                    .with_title("Baseline PNG")
                    .with_description("Optional before screenshot path for look_compare verification.")
                    .with_required(false),
            ]),
        )
        .with_title("Fix Visual Defects"),
        Prompt::new(
            "scaffold_chart",
            Some("Scaffold a clean, 19-book-compliant chart or table starter and verify zero defects."),
            Some(vec![
                PromptArgument::new("lang")
                    .with_title("Language")
                    .with_description("`py` or `ts`.")
                    .with_required(true),
                PromptArgument::new("lib")
                    .with_title("Library")
                    .with_description("e.g. recharts, observable-plot, echarts, uplot, plotly, tanstack-table, ag-grid, altair, great-tables.")
                    .with_required(true),
                PromptArgument::new("goal")
                    .with_title("Chart Goal")
                    .with_description("Optional description of the data or figure to build.")
                    .with_required(false),
            ]),
        )
        .with_title("Scaffold Clean Visualization"),
        Prompt::new(
            "audit_palette",
            Some("Check a chart palette for WCAG 2.1 contrast, OKLab saturation, and CVD colorblind collisions."),
            Some(vec![
                PromptArgument::new("colors")
                    .with_title("Colors")
                    .with_description("Comma-separated CSS/hex colors to evaluate.")
                    .with_required(true),
                PromptArgument::new("background")
                    .with_title("Background Color")
                    .with_description("Background CSS/hex color (default #ffffff).")
                    .with_required(false),
            ]),
        )
        .with_title("Audit Visualization Palette"),
    ];
    let mut result = ListPromptsResult::with_all_items(prompts);
    result.ttl_ms = Some(STATIC_CACHE_TTL_MS);
    result.cache_scope = Some(CacheScope::Public);
    result
}

/// Renders one requested prompt with argument validation.
pub(crate) fn get_prompt(request: &GetPromptRequestParams) -> Result<GetPromptResult, McpError> {
    let arg = |key: &str| -> Option<&str> {
        request
            .arguments
            .as_ref()
            .and_then(|map| map.get(key))
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    match request.name.as_str() {
        "inspect_visual" => render_inspect_prompt(arg("target"), arg("viewport"), arg("theme")),
        "fix_visual_defects" => render_fix_prompt(arg("target"), arg("baseline")),
        "scaffold_chart" => render_scaffold_prompt(arg("lang"), arg("lib"), arg("goal")),
        "audit_palette" => render_palette_prompt(arg("colors"), arg("background")),
        other => Err(McpError::invalid_params(
            format!("xpv-mcp: unknown prompt '{other}'"),
            None,
        )),
    }
}

fn render_inspect_prompt(
    target: Option<&str>,
    viewport: Option<&str>,
    theme: Option<&str>,
) -> Result<GetPromptResult, McpError> {
    let target =
        target.ok_or_else(|| McpError::invalid_params("inspect_visual requires `target`", None))?;
    let viewport = viewport.unwrap_or("1280x720");
    let theme = theme.unwrap_or("light");
    let text = format!(
        "Inspect `{target}` at `{viewport}` ({theme} theme) using `xpv`.\n\n\
         1. Call `look_inspect` with target=\"{target}\", viewport=\"{viewport}\", theme=\"{theme}\", checklist=true.\n\
         2. Visually examine the inline PNG image alongside `defects` and `dom_metrics`.\n\
         3. For any defect needing deeper justification, call `book_rule` or read `xpv://rules/<id>`.\n\
         4. Summarize findings worst-first (`wrong`, then `bad`, then `ugly`) with exact citations."
    );
    Ok(
        GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)])
            .with_description("Render and inspect visualization target"),
    )
}

fn render_fix_prompt(
    target: Option<&str>,
    baseline: Option<&str>,
) -> Result<GetPromptResult, McpError> {
    let target = target
        .ok_or_else(|| McpError::invalid_params("fix_visual_defects requires `target`", None))?;
    let compare_step = baseline.map_or_else(
        || "Save the first screenshot and pass it to `compare` on the post-fix `look_inspect` call.".to_string(),
        |b| format!("Pass compare=\"{b}\" on the post-fix `look_inspect` call (or call `look_compare`)."),
    );
    let text = format!(
        "Fix visual and data-integrity defects in `{target}`.\n\n\
         1. Run `look_inspect` on `{target}` and inspect both the inline PNG and returned defects.\n\
         2. Fix every `wrong` defect first, then `bad`, then `ugly`, consulting `xpv://rules/<id>` and `xpv://conflicts`.\n\
         3. {compare_step}\n\
         4. Re-run `look_inspect` until zero `wrong` defects remain and visual clarity is verified."
    );
    Ok(
        GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)])
            .with_description("Iterative visual defect repair loop"),
    )
}

fn render_scaffold_prompt(
    lang: Option<&str>,
    lib: Option<&str>,
    goal: Option<&str>,
) -> Result<GetPromptResult, McpError> {
    let lang =
        lang.ok_or_else(|| McpError::invalid_params("scaffold_chart requires `lang`", None))?;
    let lib = lib.ok_or_else(|| McpError::invalid_params("scaffold_chart requires `lib`", None))?;
    let starter = find_starter(Some(lang), Some(lib))
        .map_err(|err| McpError::invalid_params(err.to_string(), None))?;
    let goal_line = goal.map_or_else(String::new, |g| format!("Goal: {g}\n\n"));
    let text = format!(
        "{goal_line}Start from the clean `{}/{}` 19-book starter (`xpv://starters/{}/{}`):\n\n\
         1. Call `starter_init` with lang=\"{}\", lib=\"{}\" (and optional `out` path).\n\
         2. Adapt data and labels while keeping zero baseline, Okabe-Ito colors, right-aligned tabular numerals, and source note.\n\
         3. Verify the finished visualization with `look_inspect` and `color_check`.",
        starter.lang, starter.lib, starter.lang, starter.lib, starter.lang, starter.lib
    );
    Ok(
        GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)])
            .with_description(starter.summary),
    )
}

fn render_palette_prompt(
    colors: Option<&str>,
    background: Option<&str>,
) -> Result<GetPromptResult, McpError> {
    let colors =
        colors.ok_or_else(|| McpError::invalid_params("audit_palette requires `colors`", None))?;
    let bg = background.unwrap_or("#ffffff");
    let text = format!(
        "Audit the palette [{colors}] against background `{bg}`.\n\n\
         1. Call `color_check` with these colors and background=\"{bg}\".\n\
         2. Flag any WCAG contrast failure (< 4.5 for text, < 3.0 for graphical marks), oversaturated OKLab fill, \
            or deuteranomaly/protanomaly/tritanomaly CVD collision.\n\
         3. Propose Okabe-Ito or ColorBrewer replacements and re-verify with `color_check`."
    );
    Ok(
        GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)])
            .with_description("WCAG and CVD palette audit"),
    )
}

/// Provides autocompletion for prompt arguments and resource template parameters.
pub(crate) fn complete(request: &CompleteRequestParams) -> Result<CompleteResult, McpError> {
    let catalog = load_catalog()?;
    let prefix = request.argument.value.as_str();
    let candidates = completion_candidates(catalog, request);
    let filtered: Vec<String> = candidates
        .into_iter()
        .filter(|item| item.starts_with(prefix))
        .take(100)
        .collect();
    let info = CompletionInfo::with_all_values(filtered)
        .map_err(|err| McpError::internal_error(err, None))?;
    Ok(CompleteResult::new(info))
}

fn completion_candidates(catalog: &BookCatalog, request: &CompleteRequestParams) -> Vec<String> {
    let chosen_lang = request
        .context
        .as_ref()
        .and_then(|ctx| ctx.arguments.as_ref())
        .and_then(|args| args.get("lang"))
        .map(String::as_str);
    match (&request.r#ref, request.argument.name.as_str()) {
        (Reference::Prompt(_) | Reference::Resource(_), "book") => {
            catalog.books.keys().cloned().collect()
        }
        (Reference::Prompt(_) | Reference::Resource(_), "id") => {
            let mut ids: Vec<String> = catalog.rules.iter().map(|r| r.id.clone()).collect();
            ids.extend(catalog.findings.iter().map(|f| f.id.clone()));
            ids.sort();
            ids.dedup();
            ids
        }
        (_, "tier") => vec!["wrong".into(), "bad".into(), "ugly".into()],
        (_, "workflow") => vec!["charts".into(), "tables".into(), "views".into()],
        (_, "lang") => vec!["py".into(), "ts".into()],
        (_, "lib") => bundled_starters()
            .iter()
            .filter(|s| chosen_lang.is_none_or(|l| s.lang == l))
            .map(|s| s.lib.to_string())
            .collect(),
        _ => Vec::new(),
    }
}

fn load_catalog() -> Result<&'static BookCatalog, McpError> {
    BookCatalog::load_embedded().map_err(|err| McpError::internal_error(err.to_string(), None))
}

fn text_resource(uri: &str, mime_type: &str, text: String) -> ReadResourceResult {
    ReadResourceResult::new(vec![
        ResourceContents::text(text, uri).with_mime_type(mime_type),
    ])
    .with_ttl_ms(STATIC_CACHE_TTL_MS)
    .with_cache_scope(CacheScope::Public)
}

fn to_json<T: Serialize + ?Sized>(value: &T) -> Result<String, McpError> {
    serde_json::to_string_pretty(value)
        .map_err(|err| McpError::internal_error(err.to_string(), None))
}
