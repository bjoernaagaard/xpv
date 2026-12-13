//! Stateless `xpv look` inspection pipeline combining headless Chrome DOM/SVG/table probes,
//! Python/TypeScript AST lowering, the 65-finding typed rule registry, and 19-book citations.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};

use crate::ast_py::lower_python_source;
use crate::ast_ts::lower_typescript_source;
use crate::catalog::{BookCatalog, Tier};
use crate::cdp::render_and_probe;
use crate::compare::compare_pngs;
use crate::harness::prepare_target;
use crate::ir::FindingId;
use crate::report::{
    ChecklistItem, DomMetrics, LookReport, LookRequest, VisualDefect, ensure_parent_dir,
    is_http_url, sort_defects, summarize_defects,
};
use crate::rules::{evaluate_ast_facts, evaluate_dom};

/// Parses a `WIDTHxHEIGHT` viewport string (minimum `100x100`, e.g. `1280x720`).
pub(crate) fn parse_viewport(raw: &str) -> Result<(u32, u32)> {
    let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X')) else {
        bail!("xpv look invalid --viewport '{raw}': expected WIDTHxHEIGHT such as 1280x720");
    };
    let width: u32 = w
        .trim()
        .parse()
        .with_context(|| format!("xpv look invalid viewport width in '{raw}'"))?;
    let height: u32 = h
        .trim()
        .parse()
        .with_context(|| format!("xpv look invalid viewport height in '{raw}'"))?;
    if width < 100 || height < 100 {
        bail!("xpv look viewport '{raw}' is too small (minimum 100x100)");
    }
    Ok((width, height))
}

/// Executes full `xpv look` inspection and returns the structured `LookReport`.
pub(crate) fn inspect_visual_target(request: &LookRequest) -> Result<LookReport> {
    let catalog = BookCatalog::load_embedded()?;
    let (width, height) = parse_viewport(&request.viewport)?;

    let (mut defects, mut applied_set) = collect_static_defects(&request.target, catalog)?;
    let static_applied = !applied_set.is_empty();
    let (dom_metrics, screenshot_path, evaluated) = if request.static_only {
        (None, None, static_applied)
    } else {
        let (mut metrics, shot_path) = render_target_and_save(request, width, height)?;
        let (dom_defects, dom_applied) = evaluate_dom(&mut metrics, catalog);
        defects.extend(dom_defects);
        let rendered_applied = !dom_applied.is_empty();
        applied_set.extend(dom_applied);
        (Some(metrics), Some(shot_path), rendered_applied)
    };

    let compare = match (&request.compare, &screenshot_path) {
        (Some(before), Some(after)) => Some(compare_pngs(before, Path::new(after))?),
        _ => None,
    };

    let checklist = request
        .checklist
        .then(|| build_checklist(dom_metrics.as_ref(), catalog));

    sort_defects(&mut defects);
    let mut summary = summarize_defects(&defects, applied_set.len());
    summary.evaluated = evaluated;
    let report = LookReport {
        schema_version: 1,
        target: request.target.clone(),
        viewport: request.viewport.clone(),
        theme: request.theme,
        screenshot_path,
        dom_metrics,
        defects,
        applied_rules: applied_set.into_iter().collect(),
        summary,
        compare,
        checklist,
    };

    if let Some(session_path) = &request.session {
        append_session_entry(session_path, &report)?;
    }

    Ok(report)
}

/// Runs static AST rules, returning defects and the findings whose preconditions held.
fn collect_static_defects(
    target: &str,
    catalog: &BookCatalog,
) -> Result<(Vec<VisualDefect>, BTreeSet<FindingId>)> {
    if is_http_url(target) {
        return Ok((Vec::new(), BTreeSet::new()));
    }
    let path = Path::new(target);
    if !path.is_file() {
        return Ok((Vec::new(), BTreeSet::new()));
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("py") => {
            let source = fs::read_to_string(path).with_context(|| {
                format!("xpv look failed to read source file {}", path.display())
            })?;
            let facts = lower_python_source(path, &source);
            Ok(evaluate_ast_facts(&facts, catalog))
        }
        Some("ts" | "tsx" | "js" | "jsx") => {
            let source = fs::read_to_string(path).with_context(|| {
                format!("xpv look failed to read source file {}", path.display())
            })?;
            let facts = lower_typescript_source(path, &source);
            Ok(evaluate_ast_facts(&facts, catalog))
        }
        _ => Ok((Vec::new(), BTreeSet::new())),
    }
}

fn render_target_and_save(
    request: &LookRequest,
    width: u32,
    height: u32,
) -> Result<(DomMetrics, String)> {
    let shot_path = request
        .screenshot
        .clone()
        .unwrap_or_else(|| default_screenshot_path(&request.target));
    if let Some(before) = &request.compare {
        if !before.is_file() {
            bail!("xpv look requires a prior PNG at {}", before.display());
        }
        if shot_path.try_exists()? && same_file::is_same_file(before, &shot_path)? {
            bail!(
                "xpv look comparison requires an unused screenshot path distinct from {}",
                before.display()
            );
        }
    }
    let prepared = prepare_target(&request.target)?;
    let rendered = render_and_probe(&prepared.url, width, height, request.theme)?;
    ensure_parent_dir(&shot_path)?;
    fs::write(&shot_path, &rendered.png_bytes).with_context(|| {
        format!(
            "xpv look failed to write screenshot {}",
            shot_path.display()
        )
    })?;
    Ok((rendered.metrics, shot_path.display().to_string()))
}

/// Judgment questions a reviewer should still answer by eye, most severe first.
///
/// Every wrong-tier question is kept; bad and ugly ones fill the list up to
/// [`CHECKLIST_LEN`]. A page with two or more figures or chart-sized surfaces also gets
/// the `views` workflow.
fn build_checklist(dom_metrics: Option<&DomMetrics>, catalog: &BookCatalog) -> Vec<ChecklistItem> {
    let wf = dom_metrics.map_or("charts", |m| {
        if m.table_count > 0 && m.svg_count == 0 && m.canvas_count == 0 {
            "tables"
        } else {
            "charts"
        }
    });
    let multi_view = dom_metrics.is_some_and(|m| m.figures.len().max(m.view_count) >= 2);
    let mut seen = BTreeSet::new();
    let mut rules: Vec<_> = std::iter::once(wf)
        .chain(multi_view.then_some("views"))
        .flat_map(|w| catalog.filter_rules(Some(w), None, None))
        .filter(|r| (r.mode == "judgment" || r.mode == "hybrid") && seen.insert(r.id.as_str()))
        .collect();
    rules.sort_by_key(|r| r.tier);
    let wrong = rules.iter().filter(|r| r.tier == Tier::Wrong).count();
    rules
        .into_iter()
        .take(CHECKLIST_LEN.max(wrong))
        .map(|r| ChecklistItem {
            id: r.id.clone(),
            tier: r.tier,
            principle: r.principle.clone(),
            text: r.text.clone(),
            look: r.look.clone(),
            citation: catalog.short_citation(&r.id),
        })
        .collect()
}

const CHECKLIST_LEN: usize = 12;

fn append_session_entry(path: &Path, report: &LookReport) -> Result<()> {
    ensure_parent_dir(path)?;
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let entry = serde_json::json!({
        "timestamp_ms": timestamp_ms,
        "target": report.target,
        "viewport": report.viewport,
        "screenshot_path": report.screenshot_path,
        "summary": report.summary,
        "defect_ids": report.defects.iter().map(|d| &d.rule_id).collect::<Vec<_>>(),
        "changed_pixel_ratio": report.compare.as_ref().map(|c| c.changed_pixel_ratio),
    });
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("xpv look failed to open session log {}", path.display()))?;
    writeln!(file, "{}", serde_json::to_string(&entry)?)?;
    Ok(())
}

fn default_screenshot_path(target: &str) -> PathBuf {
    let stem = Path::new(target)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("xpv-look");
    crate::report::unique_temp_path(stem, ".xpv.png")
}
