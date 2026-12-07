//! Stateless `xpv look` inspection pipeline combining headless Chrome DOM/SVG/table probes,
//! WCAG/CVD color science, and 19-book citations.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anstyle::{AnsiColor, Style};
use anyhow::{Context as _, Result, bail};
use serde::Serialize;

use crate::ast_py::analyze_python;
use crate::ast_ts::analyze_ts;
use crate::catalog::{Catalog, Tier};
use crate::cdp::{DomMetrics, MeasuredText, render_and_probe};
use crate::cli::{LookArgs, OutputFormat, Theme};
use crate::color::{Rgb, contrast_ratio, cvd_collisions, is_oversaturated_fill, parse_color};
use crate::compare::{CompareReport, compare_pngs};
use crate::harness::prepare_target;

/// One ranked visual or data-integrity defect emitted by `xpv look`.
#[derive(Debug, Clone, Serialize)]
pub struct Defect {
    pub rule_id: String,
    pub tier: Tier,
    pub source: String,
    pub location: String,
    pub measured: String,
    pub fix: String,
    pub citation: String,
}

/// Summary counts grouped by Wilke tier.
#[derive(Debug, Clone, Serialize)]
pub struct LookSummary {
    pub wrong: usize,
    pub bad: usize,
    pub ugly: usize,
    pub total: usize,
}

/// Optional judgment review question included when `--checklist` is passed.
#[derive(Debug, Clone, Serialize)]
pub struct ChecklistItem {
    pub id: String,
    pub tier: Tier,
    pub principle: String,
    pub text: String,
    pub look: String,
    pub citation: String,
}

/// Top-level JSON report emitted by `xpv look`.
#[derive(Debug, Clone, Serialize)]
pub struct LookReport {
    pub schema_version: u32,
    pub target: String,
    pub viewport: String,
    pub theme: Theme,
    pub screenshot_path: Option<String>,
    pub dom_metrics: Option<DomMetrics>,
    pub defects: Vec<Defect>,
    pub summary: LookSummary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compare: Option<CompareReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checklist: Option<Vec<ChecklistItem>>,
}

/// Parses a `WIDTHxHEIGHT` viewport string (e.g., `1280x720`).
pub fn parse_viewport(raw: &str) -> Result<(u32, u32)> {
    let Some((w, h)) = raw.split_once('x').or_else(|| raw.split_once('X')) else {
        bail!("invalid --viewport '{raw}': expected WIDTHxHEIGHT such as 1280x720");
    };
    let width: u32 = w
        .trim()
        .parse()
        .with_context(|| format!("invalid viewport width in '{raw}'"))?;
    let height: u32 = h
        .trim()
        .parse()
        .with_context(|| format!("invalid viewport height in '{raw}'"))?;
    if width < 100 || height < 100 {
        bail!("viewport '{raw}' is too small (minimum 100x100)");
    }
    Ok((width, height))
}

/// Evaluates `DomMetrics` against visual, perceptual, and tabular presentation rules.
pub fn analyze_dom_metrics(metrics: &DomMetrics, catalog: &Catalog) -> Vec<Defect> {
    let mut defects = Vec::new();
    check_text_items(metrics, catalog, &mut defects);
    check_palette_colors(metrics, catalog, &mut defects);
    check_tables(metrics, catalog, &mut defects);
    if metrics.content_area_ratio > 0.0 && metrics.content_area_ratio < 0.15 {
        defects.push(Defect {
            rule_id: "wasted-whitespace".to_string(),
            tier: Tier::Ugly,
            source: "dom".to_string(),
            location: "document".to_string(),
            measured: format!(
                "content covers {:.1}% of {}x{} viewport",
                metrics.content_area_ratio * 100.0,
                metrics.viewport_width,
                metrics.viewport_height
            ),
            fix: "Tighten outer margins or resize figure container to fill the viewport cleanly."
                .to_string(),
            citation: catalog.short_citation("aspect-ratio"),
        });
    }
    sort_defects(&mut defects);
    defects
}

fn check_text_items(metrics: &DomMetrics, catalog: &Catalog, defects: &mut Vec<Defect>) {
    let vw = f64::from(metrics.viewport_width);
    let vh = f64::from(metrics.viewport_height);

    for item in &metrics.text_items {
        if item.font_size_px < 10.0 {
            defects.push(Defect {
                rule_id: "tiny-axis-labels".to_string(),
                tier: Tier::Bad,
                source: "dom".to_string(),
                location: item.selector.clone(),
                measured: format!("{:.1}px font on \"{}\"", item.font_size_px, item.text),
                fix: "Raise label font size to at least 11px for legibility.".to_string(),
                citation: catalog.short_citation("tiny-axis-labels"),
            });
        }
        if item.rotation_deg > 15.0 {
            defects.push(Defect {
                rule_id: "rotated-ticks".to_string(),
                tier: Tier::Bad,
                source: "dom".to_string(),
                location: item.selector.clone(),
                measured: format!("{:.0}deg rotation on \"{}\"", item.rotation_deg, item.text),
                fix: "Switch to horizontal bars or abbreviate labels so text reads horizontally."
                    .to_string(),
                citation: catalog.short_citation("rotated-ticks"),
            });
        }
        if item.x < -1.0
            || item.y < -1.0
            || item.x + item.width > vw + 1.0
            || item.y + item.height > vh + 1.0
        {
            defects.push(Defect {
                rule_id: "clipped-text".to_string(),
                tier: Tier::Bad,
                source: "dom".to_string(),
                location: item.selector.clone(),
                measured: format!(
                    "text \"{}\" extends outside {}x{} viewport",
                    item.text, metrics.viewport_width, metrics.viewport_height
                ),
                fix: "Increase container padding or shorten label so it fits inside the viewport."
                    .to_string(),
                citation: catalog.short_citation("label-collision"),
            });
        }
        if let (Some(fg), Some(bg)) = (parse_color(&item.color), parse_color(&item.background)) {
            let ratio = contrast_ratio(fg, bg);
            let min_ratio = if item.font_size_px >= 18.0 { 3.0 } else { 4.5 };
            if ratio < min_ratio {
                defects.push(Defect {
                    rule_id: "low-contrast".to_string(),
                    tier: Tier::Bad,
                    source: "dom".to_string(),
                    location: item.selector.clone(),
                    measured: format!(
                        "{ratio:.2}:1 WCAG contrast ({} on {}) for \"{}\"",
                        item.color, item.background, item.text
                    ),
                    fix: format!(
                        "Darken or lighten text color to reach at least {min_ratio:.1}:1 contrast."
                    ),
                    citation: catalog.short_citation("typography"),
                });
            }
        }
        let letters: Vec<char> = item.text.chars().filter(|c| c.is_alphabetic()).collect();
        if letters.len() >= 10 && letters.iter().all(|c| c.is_uppercase()) {
            defects.push(Defect {
                rule_id: "all-caps-text".to_string(),
                tier: Tier::Ugly,
                source: "dom".to_string(),
                location: item.selector.clone(),
                measured: format!("ALL CAPS label \"{}\"", item.text),
                fix: "Use sentence case instead of all-caps for faster reading.".to_string(),
                citation: catalog.short_citation("all-caps-text"),
            });
        }
    }

    let mut reported_pairs = BTreeSet::new();
    for (i, a) in metrics.text_items.iter().enumerate() {
        for b in metrics.text_items.iter().skip(i + 1) {
            if rects_overlap(a, b)
                && reported_pairs.insert((a.selector.clone(), b.selector.clone()))
            {
                defects.push(Defect {
                    rule_id: "label-collision".to_string(),
                    tier: Tier::Bad,
                    source: "dom".to_string(),
                    location: format!("{} <-> {}", a.selector, b.selector),
                    measured: format!("overlapping text \"{}\" and \"{}\"", a.text, b.text),
                    fix: "Reposition, stagger, or shorten labels so bounding boxes do not collide."
                        .to_string(),
                    citation: catalog.short_citation("label-collision"),
                });
            }
        }
    }
}

fn rects_overlap(a: &MeasuredText, b: &MeasuredText) -> bool {
    let margin = 1.0;
    let ax1 = a.x + margin;
    let ay1 = a.y + margin;
    let ax2 = a.x + a.width - margin;
    let ay2 = a.y + a.height - margin;
    let bx1 = b.x + margin;
    let by1 = b.y + margin;
    let bx2 = b.x + b.width - margin;
    let by2 = b.y + b.height - margin;
    ax1 < bx2 && ax2 > bx1 && ay1 < by2 && ay2 > by1
}

fn is_neutral(rgb: Rgb) -> bool {
    let max_c = rgb.r.max(rgb.g).max(rgb.b);
    let min_c = rgb.r.min(rgb.g).min(rgb.b);
    (max_c - min_c) < 0.08
}

fn check_palette_colors(metrics: &DomMetrics, catalog: &Catalog, defects: &mut Vec<Defect>) {
    let chromatic: Vec<(&str, &str, Rgb, f64)> = metrics
        .palette_colors
        .iter()
        .filter_map(|c| {
            let rgb = parse_color(&c.color)?;
            if is_neutral(rgb) {
                return None;
            }
            Some((c.color.as_str(), c.selector.as_str(), rgb, c.area))
        })
        .collect();

    if chromatic.len() > 8 {
        defects.push(Defect {
            rule_id: "too-many-colors".to_string(),
            tier: Tier::Bad,
            source: "dom".to_string(),
            location: "svg".to_string(),
            measured: format!("{} distinct chromatic series colors", chromatic.len()),
            fix: "Limit categorical color encodings to 6–8 distinct hues and group minor series."
                .to_string(),
            citation: catalog.short_citation("too-many-colors"),
        });
    }

    for (i, &(c1, s1, rgb1, area1)) in chromatic.iter().enumerate() {
        if area1 > 4000.0 && is_oversaturated_fill(rgb1) {
            defects.push(Defect {
                rule_id: "oversaturated-fill".to_string(),
                tier: Tier::Ugly,
                source: "dom".to_string(),
                location: s1.to_string(),
                measured: format!("high OKLab chroma fill {c1} over {area1:.0}px^2"),
                fix: "Desaturate large filled areas to lower visual vibration.".to_string(),
                citation: catalog.short_citation("oversaturated-fill"),
            });
        }
        for &(c2, s2, rgb2, _) in chromatic.iter().skip(i + 1) {
            let modes = cvd_collisions(rgb1, rgb2);
            if !modes.is_empty() {
                let mode_list: Vec<String> = modes.iter().map(ToString::to_string).collect();
                defects.push(Defect {
                    rule_id: "cvd-collision".to_string(),
                    tier: Tier::Bad,
                    source: "dom".to_string(),
                    location: format!("{s1} <-> {s2}"),
                    measured: format!(
                        "{c1} and {c2} collapse under {}",
                        mode_list.join(", ")
                    ),
                    fix: "Use a CVD-safe palette (Okabe-Ito or viridis) and pair color with labels or line styles."
                        .to_string(),
                    citation: catalog.short_citation("cvd-collision"),
                });
            }
        }
    }
}

fn check_tables(metrics: &DomMetrics, catalog: &Catalog, defects: &mut Vec<Defect>) {
    for tbl in &metrics.tables {
        if tbl.vertical_border_cells > 0 {
            defects.push(Defect {
                rule_id: "table-vertical-rules".to_string(),
                tier: Tier::Ugly,
                source: "dom".to_string(),
                location: tbl.selector.clone(),
                measured: format!(
                    "{}/{} cells draw vertical borders",
                    tbl.vertical_border_cells, tbl.total_cells
                ),
                fix: "Remove vertical table gridlines and separate columns with whitespace."
                    .to_string(),
                citation: catalog.short_citation("table-vertical-rules"),
            });
        }
        if tbl.zebra_striping {
            defects.push(Defect {
                rule_id: "table-zebra-striping".to_string(),
                tier: Tier::Ugly,
                source: "dom".to_string(),
                location: tbl.selector.clone(),
                measured: format!("alternating row shading across {} rows", tbl.rows),
                fix: "Drop zebra striping and use whitespace or subtle horizontal row dividers."
                    .to_string(),
                citation: catalog.short_citation("table-zebra-striping"),
            });
        }
        if tbl.left_aligned_numbers > 0 {
            defects.push(Defect {
                rule_id: "table-number-alignment".to_string(),
                tier: Tier::Bad,
                source: "dom".to_string(),
                location: tbl.selector.clone(),
                measured: format!(
                    "{}/{} numeric cells are left-aligned",
                    tbl.left_aligned_numbers, tbl.total_numbers
                ),
                fix: "Right-align numeric columns with tabular-nums so decimal places line up."
                    .to_string(),
                citation: catalog.short_citation("table-number-alignment"),
            });
        }
        if tbl.min_padding_px < 4.0 && tbl.total_cells > 0 {
            defects.push(Defect {
                rule_id: "table-cramped-cells".to_string(),
                tier: Tier::Ugly,
                source: "dom".to_string(),
                location: tbl.selector.clone(),
                measured: format!("minimum cell padding {:.1}px (< 4px)", tbl.min_padding_px),
                fix: "Add at least 6px vertical and 8px horizontal cell padding.".to_string(),
                citation: catalog.short_citation("table-cramped-cells"),
            });
        }
        for header in &tbl.headers {
            if header.contains('_') && !header.contains(' ') {
                defects.push(Defect {
                    rule_id: "table-raw-header".to_string(),
                    tier: Tier::Ugly,
                    source: "dom".to_string(),
                    location: tbl.selector.clone(),
                    measured: format!("raw identifier header \"{header}\""),
                    fix: "Replace snake_case column names with human-readable labels and units."
                        .to_string(),
                    citation: catalog.short_citation("table-raw-header"),
                });
            }
        }
    }
}

/// Sorts defects worst-first (`wrong` -> `bad` -> `ugly`), then by `rule_id` and `location`.
pub fn sort_defects(defects: &mut [Defect]) {
    defects.sort_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| a.rule_id.cmp(&b.rule_id))
            .then_with(|| a.location.cmp(&b.location))
    });
}

/// Summarizes defect counts by tier.
pub fn summarize_defects(defects: &[Defect]) -> LookSummary {
    let wrong = defects.iter().filter(|d| d.tier == Tier::Wrong).count();
    let bad = defects.iter().filter(|d| d.tier == Tier::Bad).count();
    let ugly = defects.iter().filter(|d| d.tier == Tier::Ugly).count();
    LookSummary {
        wrong,
        bad,
        ugly,
        total: defects.len(),
    }
}

/// Executes full `xpv look` inspection and returns the structured `LookReport`.
pub fn inspect(args: &LookArgs) -> Result<LookReport> {
    let catalog = Catalog::load()?;
    let (width, height) = parse_viewport(&args.viewport)?;
    let is_url = args.target.starts_with("http://") || args.target.starts_with("https://");

    let mut defects = Vec::new();
    if !is_url {
        let path = Path::new(&args.target);
        if path.is_file() {
            defects.extend(analyze_source_file(path, catalog)?);
        }
    }

    let (dom_metrics, screenshot_path) = if args.static_only {
        (None, None)
    } else {
        let prepared = prepare_target(&args.target)?;
        let rendered = render_and_probe(&prepared.url, width, height, args.theme)?;
        let shot_path = args
            .screenshot
            .clone()
            .unwrap_or_else(|| default_screenshot_path(&args.target));
        if let Some(parent) = shot_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(&shot_path, &rendered.png_bytes)
            .with_context(|| format!("failed to write screenshot {}", shot_path.display()))?;
        defects.extend(analyze_dom_metrics(&rendered.metrics, catalog));
        (
            Some(rendered.metrics),
            Some(shot_path.display().to_string()),
        )
    };

    let compare = match (&args.compare, &screenshot_path) {
        (Some(before), Some(after)) => Some(compare_pngs(before, Path::new(after))?),
        _ => None,
    };

    let checklist = if args.checklist {
        let wf = dom_metrics.as_ref().map_or("charts", |m| {
            if m.table_count > 0 && m.svg_count == 0 && m.canvas_count == 0 {
                "tables"
            } else {
                "charts"
            }
        });
        Some(
            catalog
                .filter_rules(Some(wf), None, None)
                .into_iter()
                .filter(|r| r.mode == "judgment" || r.mode == "hybrid")
                .take(12)
                .map(|r| ChecklistItem {
                    id: r.id.clone(),
                    tier: r.tier,
                    principle: r.principle.clone(),
                    text: r.text.clone(),
                    look: r.look.clone(),
                    citation: catalog.short_citation(&r.id),
                })
                .collect(),
        )
    } else {
        None
    };

    sort_defects(&mut defects);
    let summary = summarize_defects(&defects);
    let report = LookReport {
        schema_version: 1,
        target: args.target.clone(),
        viewport: args.viewport.clone(),
        theme: args.theme,
        screenshot_path,
        dom_metrics,
        defects,
        summary,
        compare,
        checklist,
    };

    if let Some(session_path) = &args.session {
        append_session_entry(session_path, &report)?;
    }

    Ok(report)
}

/// Runs `xpv look` and prints the formatted report to stdout.
pub fn run_look(args: &LookArgs) -> Result<()> {
    let report = inspect(args)?;
    emit_report(&report, args.format)
}

fn append_session_entry(path: &Path, report: &LookReport) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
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
        .with_context(|| format!("failed to open session log {}", path.display()))?;
    writeln!(file, "{}", serde_json::to_string(&entry)?)?;
    Ok(())
}

fn analyze_source_file(path: &Path, catalog: &Catalog) -> Result<Vec<Defect>> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("py") => {
            let source = fs::read_to_string(path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            Ok(analyze_python(path, &source, catalog))
        }
        Some("ts" | "tsx" | "js" | "jsx") => {
            let source = fs::read_to_string(path)
                .with_context(|| format!("failed to read {}", path.display()))?;
            Ok(analyze_ts(path, &source, catalog))
        }
        _ => Ok(Vec::new()),
    }
}

fn default_screenshot_path(target: &str) -> PathBuf {
    let stem = Path::new(target)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("xpv-look");
    std::env::temp_dir().join(format!("{stem}.xpv.png"))
}

fn emit_report(report: &LookReport, format: OutputFormat) -> Result<()> {
    let mut out = anstream::stdout().lock();
    match format {
        OutputFormat::Json => {
            writeln!(out, "{}", serde_json::to_string_pretty(report)?)?;
        }
        OutputFormat::Text => {
            let header = Style::new().bold().fg_color(Some(AnsiColor::Cyan.into()));
            let reset = Style::new();
            writeln!(
                out,
                "{header}xpv look{reset} {} ({}, {}) — {} wrong, {} bad, {} ugly",
                report.target,
                report.viewport,
                match report.theme {
                    Theme::Light => "light",
                    Theme::Dark => "dark",
                },
                report.summary.wrong,
                report.summary.bad,
                report.summary.ugly
            )?;
            if let Some(shot) = &report.screenshot_path {
                writeln!(out, "  screenshot: {shot}")?;
            }
            for d in &report.defects {
                let color = match d.tier {
                    Tier::Wrong => AnsiColor::Red,
                    Tier::Bad => AnsiColor::Yellow,
                    Tier::Ugly => AnsiColor::Blue,
                };
                let badge = Style::new().bold().fg_color(Some(color.into()));
                writeln!(
                    out,
                    "  {badge}[{:5}]{reset} {} ({}) — {} [{}]",
                    d.tier.as_str(),
                    d.rule_id,
                    d.location,
                    d.measured,
                    d.citation
                )?;
                writeln!(out, "          fix: {}", d.fix)?;
            }
        }
    }
    Ok(())
}
