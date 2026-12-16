//! Stateless `xpv look` inspection pipeline combining headless Chrome DOM/SVG/table probes,
//! Python/TypeScript AST lowering, the typed finding rule registry, and v2 catalog metadata.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use serde::Serialize;

use crate::ast_py::lower_python_source;
use crate::ast_ts::lower_typescript_source;
use crate::catalog::{Profile, RuleCatalog, RuleFilter, RuleMode, Severity};
use crate::cdp::render_and_probe;
use crate::compare::compare_pngs;
use crate::harness::prepare_target;
use crate::ir::FindingId;
use crate::probe_metrics::DomMetrics;
use crate::report::{
    ChecklistItem, LookReport, LookRequest, LookSummary, RuleCoverage, VisualDefect, sort_defects,
    summarize_defects,
};
use crate::rules::{evaluate_ast_facts, evaluate_dom};
use crate::target_io::{TargetKind, ensure_parent_dir, is_http_url};

/// Target number of checklist items when error-severity rules do not already exceed it.
const CHECKLIST_LEN: usize = 12;
/// Maximum ASCII length kept from a target stem when naming temporary screenshots.
const MAX_SCREENSHOT_STEM_LEN: usize = 64;

#[derive(Serialize)]
struct SessionLogEntry<'a> {
    timestamp_ms: u128,
    target: &'a str,
    viewport: &'a str,
    screenshot_path: Option<&'a str>,
    summary: &'a LookSummary,
    defect_ids: Vec<FindingId>,
    changed_pixel_ratio: Option<f64>,
}

/// Executes full `xpv look` inspection and returns the structured `LookReport`.
pub(crate) fn inspect_visual_target(request: LookRequest) -> Result<LookReport> {
    let catalog = RuleCatalog::load_embedded()?;

    let (dom_metrics, screenshot_path, rendered_profile, mut defects, applied_set, evaluated) =
        if request.static_only {
            let profile = request.profile.resolve(None);
            let (static_defects, static_applied) =
                collect_static_defects(&request.target, catalog, profile)?;
            let evaluated = !static_applied.is_empty();
            (
                None,
                None,
                profile,
                static_defects,
                static_applied,
                evaluated,
            )
        } else {
            let (mut metrics, shot_path) = render_target_and_save(&request)?;
            let profile = request.profile.resolve(Some(&metrics));
            let (mut defects, mut applied_set) =
                collect_static_defects(&request.target, catalog, profile)?;
            let (dom_defects, dom_applied) = evaluate_dom(&mut metrics, catalog, profile);
            defects.extend(dom_defects);
            let rendered_applied = !dom_applied.is_empty();
            applied_set.extend(dom_applied);
            (
                Some(metrics),
                Some(shot_path),
                profile,
                defects,
                applied_set,
                rendered_applied,
            )
        };

    let compare = match (&request.compare, &screenshot_path) {
        (Some(before), Some(after)) => Some(compare_pngs(before, Path::new(after))?),
        _ => None,
    };

    let checklist = request
        .checklist
        .then(|| build_checklist(rendered_profile, catalog));

    sort_defects(&mut defects);
    let summary = summarize_defects(
        &defects,
        RuleCoverage {
            applied: applied_set.len(),
            evaluated,
        },
    );
    let probe_errors = dom_metrics
        .iter()
        .flat_map(|m| &m.figures)
        .filter_map(|figure| {
            let error = figure.facts.as_ref()?.error.as_ref()?;
            Some(format!("{}: {error}", figure.location()))
        })
        .collect();
    let report = LookReport {
        schema_version: 2,
        target: request.target,
        viewport: request.viewport.to_string(),
        theme: request.theme,
        profile: rendered_profile,
        screenshot_path,
        dom_metrics,
        probe_errors,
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
    catalog: &RuleCatalog,
    profile: Profile,
) -> Result<(Vec<VisualDefect>, BTreeSet<FindingId>)> {
    if is_http_url(target) {
        return Ok((Vec::new(), BTreeSet::new()));
    }
    let path = Path::new(target);
    if !path.exists() {
        bail!("xpv look target path does not exist: {target}");
    }
    if !path.is_file() {
        bail!("xpv look target is not a file: {target}");
    }
    let lower = match TargetKind::from_path(path) {
        TargetKind::Python => lower_python_source,
        TargetKind::Node | TargetKind::Jsx => lower_typescript_source,
        TargetKind::Image(_) | TargetKind::Document => return Ok((Vec::new(), BTreeSet::new())),
    };
    let source = fs::read_to_string(path)
        .with_context(|| format!("xpv look failed to read source file {}", path.display()))?;
    Ok(evaluate_ast_facts(lower(path, &source), catalog, profile))
}

fn render_target_and_save(request: &LookRequest) -> Result<(DomMetrics, String)> {
    if let Some(before) = &request.compare {
        if !before.is_file() {
            bail!("xpv look requires a prior PNG at {}", before.display());
        }
        if let Some(path) = &request.screenshot
            && path.try_exists()?
            && same_file::is_same_file(before, path)?
        {
            bail!(
                "xpv look comparison requires an unused screenshot path distinct from {}",
                before.display()
            );
        }
    }
    let prepared = prepare_target(&request.target)?;
    let rendered = render_and_probe(
        &prepared.url,
        request.viewport.width,
        request.viewport.height,
        request.theme,
    )?;
    let shot_path = if let Some(path) = &request.screenshot {
        ensure_parent_dir(path)?;
        fs::write(path, &rendered.png_bytes)
            .with_context(|| format!("xpv look failed to write screenshot {}", path.display()))?;
        path.clone()
    } else {
        let mut file = default_screenshot(&request.target)?;
        file.write_all(&rendered.png_bytes)?;
        file.keep()?.1
    };
    Ok((rendered.metrics, shot_path.display().to_string()))
}

/// Checklist rules a reviewer should still answer by eye, most severe first.
fn build_checklist(profile: Profile, catalog: &RuleCatalog) -> Vec<ChecklistItem> {
    let mut rules: Vec<_> = catalog
        .filter_rules(RuleFilter {
            profile: Some(profile),
            ..RuleFilter::default()
        })
        .into_iter()
        .filter(|r| matches!(r.mode, RuleMode::Checklist | RuleMode::Hybrid))
        .collect();
    rules.sort_by_key(|r| r.severity);
    let errors = rules
        .iter()
        .filter(|r| r.severity == Severity::Error)
        .count();
    rules
        .into_iter()
        .take(CHECKLIST_LEN.max(errors))
        .map(|r| ChecklistItem {
            id: r.id.clone(),
            group: r.group.clone(),
            severity: r.severity,
            invariant: r.invariant.clone(),
            measure: r.measure.clone(),
            fix: r.fix.clone(),
            standards: r.standards.clone(),
        })
        .collect()
}

fn append_session_entry(path: &Path, report: &LookReport) -> Result<()> {
    ensure_parent_dir(path)?;
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let entry = SessionLogEntry {
        timestamp_ms,
        target: &report.target,
        viewport: &report.viewport,
        screenshot_path: report.screenshot_path.as_deref(),
        summary: &report.summary,
        defect_ids: report.defects.iter().map(|d| d.rule_id).collect(),
        changed_pixel_ratio: report.compare.as_ref().map(|c| c.changed_pixel_ratio),
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("xpv look failed to open session log {}", path.display()))?;
    let mut line = serde_json::to_vec(&entry)?;
    line.push(b'\n');
    file.write_all(&line)?;
    Ok(())
}

fn sanitize_filename_stem(raw: &str) -> String {
    let mut sanitized = String::with_capacity(raw.len().min(MAX_SCREENSHOT_STEM_LEN));
    let mut prev_dash = true;
    for ch in raw.chars() {
        if sanitized.len() >= MAX_SCREENSHOT_STEM_LEN {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' {
            sanitized.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            sanitized.push('-');
            prev_dash = true;
        }
    }
    sanitized.trim_end_matches('-').to_owned()
}

fn default_screenshot(target: &str) -> std::io::Result<tempfile::NamedTempFile> {
    let prefix = if is_http_url(target) {
        "xpv-url-".to_owned()
    } else {
        let raw_stem = Path::new(target)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("xpv-look");
        let sanitized = sanitize_filename_stem(raw_stem);
        let stem = if sanitized.is_empty() {
            "xpv-look"
        } else {
            sanitized.as_str()
        };
        format!("{stem}-")
    };
    tempfile::Builder::new()
        .prefix(&prefix)
        .suffix(".xpv.png")
        .tempfile()
}

#[cfg(test)]
mod tests {
    #[test]
    fn screenshot_stem_boundaries() {
        for (raw, expected) in [
            ("https://host:8080/a?q=b#c", "https-host-8080-a-q-b-c"),
            ("...A_b /#% chart!!", "A_b-chart"),
            ("", ""),
            ("!?😃", ""),
            (
                &"x".repeat(65),
                "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            ),
        ] {
            assert_eq!(super::sanitize_filename_stem(raw), expected, "{raw:?}");
        }
    }
}
