//! Stateless `xpv look` inspection pipeline combining headless Chrome DOM/SVG/table probes,
//! WCAG/CVD color science, and 19-book citations.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};

use crate::ast_py::analyze_python_source;
use crate::ast_ts::analyze_typescript_source;
use crate::catalog::{BookCatalog, Tier};
use crate::cdp::render_and_probe;
use crate::color::{
    SrgbColor, contrast_ratio, cvd_collisions, is_oversaturated_fill, looks_sequential,
    parse_css_color,
};
use crate::compare::compare_pngs;
use crate::figure::analyze_figures;
use crate::harness::prepare_target;
use crate::ir::{AreaPx, Contrast, Deg, FigureKind, FindingId, MarkKind, Px, RuleSource};
use crate::report::{
    ChecklistItem, DefectRule, DomMetrics, LookReport, LookRequest, MeasuredTable, MeasuredText,
    PageRect, VisualDefect, ensure_parent_dir, is_http_url, sort_defects, summarize_defects,
};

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

/// Tracks which catalog finding IDs were applied per figure and at the page level.
struct AppliedTracker {
    by_figure: Vec<BTreeSet<FindingId>>,
    page: BTreeSet<FindingId>,
}

impl AppliedTracker {
    fn new(figure_count: usize) -> Self {
        Self {
            by_figure: vec![BTreeSet::new(); figure_count],
            page: BTreeSet::new(),
        }
    }

    fn record(&mut self, figure: Option<usize>, rule_id: FindingId) {
        self.page.insert(rule_id);
        if let Some(idx) = figure
            && let Some(slot) = self.by_figure.get_mut(idx)
        {
            slot.insert(rule_id);
        }
    }
}

/// Evaluates `DomMetrics` against visual, perceptual, and tabular presentation rules,
/// populating each figure's `applied_rules` and returning `(defects, page_applied_rules)`.
pub(crate) fn analyze_dom_metrics(
    metrics: &mut DomMetrics,
    catalog: &BookCatalog,
) -> (Vec<VisualDefect>, Vec<FindingId>) {
    let mut defects = Vec::new();
    let mut applied = AppliedTracker::new(metrics.figures.len());
    let texts = texts_with_canvas_text(metrics);
    for item in &texts {
        check_single_text_item(item, catalog, &mut defects, &mut applied);
    }
    check_text_collisions(&texts, catalog, &mut defects, &mut applied);
    check_palette_colors(metrics, catalog, &mut defects, &mut applied);
    for tbl in &metrics.tables {
        check_single_table(tbl, catalog, &mut defects, &mut applied);
    }
    check_whitespace(metrics, catalog, &mut defects, &mut applied);
    let fig_analysis = analyze_figures(metrics, catalog);
    defects.extend(fig_analysis.defects);
    for (idx, fig_rules) in fig_analysis.applied_by_figure.into_iter().enumerate() {
        for rule in fig_rules {
            applied.record(Some(idx), rule);
        }
    }
    for d in &defects {
        applied.record(d.figure, d.rule_id);
    }
    for (fig, rules) in metrics.figures.iter_mut().zip(applied.by_figure) {
        fig.applied_rules = rules.into_iter().collect();
    }
    sort_defects(&mut defects);
    (defects, applied.page.into_iter().collect())
}

/// DOM text plus text that canvas libraries report with a page box, so the same text
/// rules (size, angle, contrast, clipping, collisions) cover canvas charts.
fn texts_with_canvas_text(metrics: &DomMetrics) -> Vec<MeasuredText> {
    let mut texts = metrics.text_items.clone();
    for (index, figure) in metrics.figures.iter().enumerate() {
        let Some(facts) = &figure.facts else { continue };
        for vt in &facts.virtual_texts {
            let (Some(x), Some(y), Some(width), Some(height)) = (vt.x, vt.y, vt.width, vt.height)
            else {
                continue;
            };
            texts.push(MeasuredText {
                selector: format!("{} canvas text", figure.selector),
                text: vt.text.clone(),
                x,
                y,
                width,
                height,
                lines: vec![[x, y, width, height]],
                clip: Some(PageRect {
                    x: figure.x,
                    y: figure.y,
                    width: figure.width,
                    height: figure.height,
                }),
                font_size_px: vt.font_size_px,
                color: vt.color.clone(),
                background: facts
                    .background
                    .clone()
                    .unwrap_or_else(|| "rgb(255, 255, 255)".to_string()),
                rotation_deg: vt.rotation_deg,
                is_svg: true,
                is_code: false,
                figure: Some(index),
                visible: None,
            });
        }
    }
    texts
}

fn check_whitespace(
    metrics: &DomMetrics,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    // Only a single-view target (no scrolling) can waste its viewport; a long page cannot.
    let single_view = f64::from(metrics.scroll_height) <= f64::from(metrics.viewport_height) * 1.25
        && metrics.figures.len() == 1
        && metrics.figures[0].kind != FigureKind::Table;
    if single_view {
        applied.record(Some(0), FindingId::WastedWhitespace);
        let content_ratio = metrics.content_area_ratio.value();
        if content_ratio > 0.0 && content_ratio < 0.15 {
            defects.push(VisualDefect::from_catalog(catalog, DefectRule { rule_id: FindingId::WastedWhitespace, tier: Tier::Ugly, source: RuleSource::Dom, fix: "Tighten outer margins or resize figure container to fill the viewport cleanly." }, "document", format!(
                    "content covers {:.1}% of {}x{} viewport",
                    content_ratio * 100.0,
                    metrics.viewport_width,
                    metrics.viewport_height
                )));
        }
        return;
    }
    for (idx, fig) in metrics.figures.iter().enumerate() {
        if fig.kind == FigureKind::Table || fig.width <= 0.0 || fig.height <= 0.0 {
            continue;
        }
        let Some(facts) = &fig.facts else { continue };
        if facts.panels.is_empty() {
            continue;
        }
        applied.record(Some(idx), FindingId::WastedWhitespace);
        let panels_area: f64 = facts.panels.iter().map(|p| p.width * p.height).sum();
        let ratio = panels_area / (fig.width * fig.height);
        if panels_area > 0.0 && ratio < 0.15 {
            defects.push(
                VisualDefect::from_catalog(
                    catalog,
                    DefectRule {
                        rule_id: FindingId::WastedWhitespace,
                        tier: Tier::Ugly,
                        source: RuleSource::Dom,
                        fix: "Tighten figure margins so the plot area fills its frame cleanly.",
                    },
                    format!("{} [{}]", fig.selector, fig.backend),
                    format!("plot panels cover {:.1}% of figure box", ratio * 100.0),
                )
                .in_figure(Some(idx)),
            );
        }
    }
}

fn check_single_text_item(
    item: &MeasuredText,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    if item.figure.is_some() {
        applied.record(item.figure, FindingId::TinyAxisLabels);
        if item.font_size_px < Px(9.0) {
            defects.push(
                VisualDefect::from_catalog(
                    catalog,
                    DefectRule {
                        rule_id: FindingId::TinyAxisLabels,
                        tier: Tier::Bad,
                        source: RuleSource::Dom,
                        fix: "Raise label font size to at least 11px for legibility.",
                    },
                    item.selector.clone(),
                    format!(
                        "{:.1}px font on \"{}\"",
                        item.font_size_px.value(),
                        item.text
                    ),
                )
                .in_figure(item.figure),
            );
        }
    }
    if item.figure.is_some() {
        applied.record(item.figure, FindingId::RotatedTicks);
    }
    if item.rotation_deg > Deg(15.0) {
        defects.push(
            VisualDefect::from_catalog(
                catalog,
                DefectRule {
                    rule_id: FindingId::RotatedTicks,
                    tier: Tier::Bad,
                    source: RuleSource::Dom,
                    fix: "Switch to horizontal bars or abbreviate labels so text reads horizontally.",
                },
                item.selector.clone(),
                format!("{:.0}deg rotation on \"{}\"", item.rotation_deg.value(), item.text),
            )
            .in_figure(item.figure),
        );
    }
    if item.figure.is_some() && item.clip.is_some() {
        applied.record(item.figure, FindingId::ClippedText);
    }
    if let Some(overflow) = clipped_overflow_px(item) {
        defects.push(
            VisualDefect::from_catalog(
                catalog,
                DefectRule {
                    rule_id: FindingId::ClippedText,
                    tier: Tier::Bad,
                    source: RuleSource::Dom,
                    fix: "Increase container padding or shorten label so it fits inside its box.",
                },
                item.selector.clone(),
                format!("text \"{}\" is cut off by {overflow:.0}px", item.text),
            )
            .in_figure(item.figure),
        );
    }
    check_text_contrast_and_case(item, catalog, defects, applied);
}

/// Pixels of `item` hidden by its clipping box, when more than one pixel is hidden.
fn clipped_overflow_px(item: &MeasuredText) -> Option<f64> {
    let clip = item.clip?;
    let hidden = [
        clip.x - item.x,
        clip.y - item.y,
        (item.x + item.width) - (clip.x + clip.width),
        (item.y + item.height) - (clip.y + clip.height),
    ]
    .into_iter()
    .fold(0.0_f64, f64::max);
    // Text boxes include ascent and descent padding: overshoot under about a third of the
    // font size cuts no glyphs.
    (hidden > (item.font_size_px.value() * 0.35).max(2.0)).then_some(hidden)
}

fn check_text_contrast_and_case(
    item: &MeasuredText,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    if let (Some(fg), Some(bg)) = (
        parse_css_color(&item.color),
        parse_css_color(&item.background),
    ) {
        if item.figure.is_some() {
            applied.record(item.figure, FindingId::LowContrast);
        }
        let ratio = Contrast(contrast_ratio(fg, bg));
        let min_ratio = if item.font_size_px >= Px(18.0) {
            Contrast(3.0)
        } else {
            Contrast(4.5)
        };
        if ratio < min_ratio {
            defects.push(
                VisualDefect::from_catalog(
                    catalog,
                    DefectRule {
                        rule_id: FindingId::LowContrast,
                        tier: Tier::Bad,
                        source: RuleSource::Dom,
                        fix: &format!(
                            "Darken or lighten text color to reach at least {:.1}:1 contrast.",
                            min_ratio.value()
                        ),
                    },
                    item.selector.clone(),
                    format!(
                        "{:.2}:1 WCAG contrast ({} on {}) for \"{}\"",
                        ratio.value(),
                        item.color,
                        item.background,
                        item.text
                    ),
                )
                .in_figure(item.figure),
            );
        }
    }
    let letters: Vec<char> = item.text.chars().filter(|c| c.is_alphabetic()).collect();
    // A single word in capitals (`REVENUE_SKIM_BUFFER`, `PERCENTILES`) is a name or an
    // acronym, not shouted prose.
    let identifier = !item.text.trim().contains(' ');
    if !item.is_code && !identifier && letters.len() >= 10 {
        if item.figure.is_some() {
            applied.record(item.figure, FindingId::AllCapsText);
        }
        if letters.iter().all(|c| c.is_uppercase()) {
            defects.push(
                VisualDefect::from_catalog(
                    catalog,
                    DefectRule {
                        rule_id: FindingId::AllCapsText,
                        tier: Tier::Ugly,
                        source: RuleSource::Dom,
                        fix: "Use sentence case instead of all-caps for faster reading.",
                    },
                    item.selector.clone(),
                    format!("ALL CAPS label \"{}\"", item.text),
                )
                .in_figure(item.figure),
            );
        }
    }
}

/// Reports pairs of text runs in the same figure (or both outside figures) whose rendered
/// line boxes overlap by more than 40% of the shorter line height.
fn check_text_collisions(
    items: &[MeasuredText],
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    let mut fig_text_counts: std::collections::BTreeMap<usize, usize> =
        std::collections::BTreeMap::new();
    for item in items {
        if !item.is_code
            && let Some(fi) = item.figure
        {
            *fig_text_counts.entry(fi).or_insert(0) += 1;
        }
    }
    for (fi, count) in fig_text_counts {
        if count >= 2 {
            applied.record(Some(fi), FindingId::LabelCollision);
        }
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| items[a].y.total_cmp(&items[b].y));
    let mut reported_pairs = BTreeSet::new();
    for (pos, &i) in order.iter().enumerate() {
        let a = &items[i];
        let a_bottom = a.y + a.height;
        for &j in &order[pos + 1..] {
            let b = &items[j];
            if b.y >= a_bottom {
                break;
            }
            // Code listings scroll and wrap on their own terms; xpv inspects charts and tables.
            if a.figure != b.figure || (a.is_code && b.is_code) || !lines_collide(a, b) {
                continue;
            }
            if reported_pairs.insert((a.selector.clone(), b.selector.clone())) {
                defects.push(VisualDefect::from_catalog(catalog, DefectRule { rule_id: FindingId::LabelCollision, tier: Tier::Bad, source: RuleSource::Dom, fix: "Reposition, stagger, or shorten labels so bounding boxes do not collide." }, format!("{} <-> {}", a.selector, b.selector), format!("overlapping text \"{}\" and \"{}\"", a.text, b.text)).in_figure(a.figure));
            }
        }
    }
}

/// Line boxes cut to what is on screen, so text scrolled out of view cannot collide.
fn line_boxes(item: &MeasuredText) -> Vec<[f64; 4]> {
    let lines = if item.lines.is_empty() {
        vec![[item.x, item.y, item.width, item.height]]
    } else {
        item.lines.clone()
    };
    let Some(v) = item.visible else { return lines };
    lines
        .into_iter()
        .filter_map(|[x, y, w, h]| {
            let x1 = x.max(v.x);
            let y1 = y.max(v.y);
            let x2 = (x + w).min(v.x + v.width);
            let y2 = (y + h).min(v.y + v.height);
            (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
        })
        .collect()
}

fn lines_collide(a: &MeasuredText, b: &MeasuredText) -> bool {
    let (la, lb) = (line_boxes(a), line_boxes(b));
    la.iter().any(|ra| {
        lb.iter().any(|rb| {
            let dx = (ra[0] + ra[2]).min(rb[0] + rb[2]) - ra[0].max(rb[0]);
            let dy = (ra[1] + ra[3]).min(rb[1] + rb[3]) - ra[1].max(rb[1]);
            dx > 2.0 && dy > 0.4 * ra[3].min(rb[3])
        })
    })
}

fn is_neutral(rgb: SrgbColor) -> bool {
    let max_c = rgb.r.max(rgb.g).max(rgb.b);
    let min_c = rgb.r.min(rgb.g).min(rgb.b);
    (max_c - min_c) < 0.08
}

fn check_palette_colors(
    metrics: &DomMetrics,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    let figure_ids: BTreeSet<Option<usize>> =
        metrics.palette_colors.iter().map(|c| c.figure).collect();
    for figure in figure_ids {
        let has_cells = figure
            .and_then(|i| metrics.figures.get(i))
            .and_then(|f| f.facts.as_ref())
            .is_some_and(|f| f.mark_count(&MarkKind::Cell) > 0 || !f.continuous_colors.is_empty());
        if has_cells {
            continue;
        }
        let chromatic: Vec<(&str, &str, SrgbColor, AreaPx)> = metrics
            .palette_colors
            .iter()
            .filter(|c| c.figure == figure)
            .filter_map(|c| {
                let rgb = parse_css_color(&c.color)?;
                (!is_neutral(rgb)).then_some((c.color.as_str(), c.selector.as_str(), rgb, c.area))
            })
            .collect();
        check_figure_palette(&chromatic, figure, catalog, defects, applied);
    }
}

fn check_figure_palette(
    chromatic: &[(&str, &str, SrgbColor, AreaPx)],
    figure: Option<usize>,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    // More than 16 colours, or a set ordered like a sequential ramp, is a continuous scale
    // (heatmap cells, gradients), not categories.
    let rgbs: Vec<SrgbColor> = chromatic.iter().map(|c| c.2).collect();
    if chromatic.len() > 16 || (chromatic.len() > 8 && looks_sequential(&rgbs)) {
        return;
    }
    if chromatic.len() >= 2 {
        applied.record(figure, FindingId::TooManyColors);
        applied.record(figure, FindingId::CvdCollision);
    }
    if chromatic.iter().any(|c| c.3 > AreaPx(4000.0)) {
        applied.record(figure, FindingId::OversaturatedFill);
    }
    if chromatic.len() > 8 {
        defects.push(VisualDefect::from_catalog(catalog, DefectRule { rule_id: FindingId::TooManyColors, tier: Tier::Bad, source: RuleSource::Dom, fix: "Limit categorical color encodings to 6–8 distinct hues and group minor series." }, "svg", format!("{} distinct chromatic series colors", chromatic.len())).in_figure(figure));
    }
    for (i, &(c1, s1, rgb1, area1)) in chromatic.iter().enumerate() {
        if area1 > AreaPx(4000.0) && is_oversaturated_fill(rgb1) {
            defects.push(
                VisualDefect::from_catalog(
                    catalog,
                    DefectRule {
                        rule_id: FindingId::OversaturatedFill,
                        tier: Tier::Ugly,
                        source: RuleSource::Dom,
                        fix: "Desaturate large filled areas to lower visual vibration.",
                    },
                    s1,
                    format!("high OKLab chroma fill {c1} over {:.0}px^2", area1.value()),
                )
                .in_figure(figure),
            );
        }
        for &(c2, s2, rgb2, _) in chromatic.iter().skip(i + 1) {
            let modes = cvd_collisions(rgb1, rgb2);
            if !modes.is_empty() {
                let mode_list: Vec<String> = modes.iter().map(ToString::to_string).collect();
                defects.push(VisualDefect::from_catalog(catalog, DefectRule { rule_id: FindingId::CvdCollision, tier: Tier::Bad, source: RuleSource::Dom, fix: "Use a CVD-safe palette (Okabe-Ito or viridis) and pair color with labels or line styles." }, format!("{s1} <-> {s2}"), format!("{c1} and {c2} collapse under {}", mode_list.join(", "))).in_figure(figure));
            }
        }
    }
}

fn check_single_table(
    tbl: &MeasuredTable,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    let rule = |rule_id, tier, fix| DefectRule {
        rule_id,
        tier,
        source: RuleSource::Dom,
        fix,
    };
    let mut push = |r: DefectRule<'_>, measured: String| {
        defects.push(
            VisualDefect::from_catalog(catalog, r, tbl.selector.clone(), measured)
                .in_figure(tbl.figure),
        );
    };
    if tbl.total_cells > 0 {
        applied.record(tbl.figure, FindingId::TableVerticalRules);
        applied.record(tbl.figure, FindingId::TableCrampedCells);
    }
    if tbl.vertical_border_cells > 0 {
        push(
            rule(
                FindingId::TableVerticalRules,
                Tier::Ugly,
                "Remove vertical table gridlines and separate columns with whitespace.",
            ),
            format!(
                "{}/{} cells draw vertical borders",
                tbl.vertical_border_cells, tbl.total_cells
            ),
        );
    }
    if tbl.rows >= 4 {
        applied.record(tbl.figure, FindingId::TableZebraStriping);
    }
    if tbl.zebra_striping {
        push(
            rule(
                FindingId::TableZebraStriping,
                Tier::Ugly,
                "Drop zebra striping and use whitespace or subtle horizontal row dividers.",
            ),
            format!("alternating row shading across {} rows", tbl.rows),
        );
    }
    if tbl.total_numbers > 0 {
        applied.record(tbl.figure, FindingId::TableNumberAlignment);
    }
    if tbl.left_aligned_numbers > 0 {
        push(
            rule(
                FindingId::TableNumberAlignment,
                Tier::Bad,
                "Right-align numeric columns with tabular-nums so decimal places line up.",
            ),
            format!(
                "{}/{} numeric cells are left-aligned",
                tbl.left_aligned_numbers, tbl.total_numbers
            ),
        );
    }
    check_table_padding_and_headers(tbl, catalog, defects, applied);
}

fn check_table_padding_and_headers(
    tbl: &MeasuredTable,
    catalog: &BookCatalog,
    defects: &mut Vec<VisualDefect>,
    applied: &mut AppliedTracker,
) {
    if tbl.total_cells > 0 && (tbl.min_row_padding_px < Px(4.0) || tbl.min_column_gap_px < Px(8.0))
    {
        defects.push(
            VisualDefect::from_catalog(
                catalog,
                DefectRule {
                    rule_id: FindingId::TableCrampedCells,
                    tier: Tier::Ugly,
                    source: RuleSource::Dom,
                    fix: "Add at least 6px vertical and 8px horizontal cell padding.",
                },
                tbl.selector.clone(),
                format!(
                    "row padding {:.1}px (< 4px) or column gap {:.1}px (< 8px)",
                    tbl.min_row_padding_px.value(),
                    tbl.min_column_gap_px.value()
                ),
            )
            .in_figure(tbl.figure),
        );
    }
    if !tbl.headers.is_empty() {
        applied.record(tbl.figure, FindingId::TableRawHeader);
    }
    for header in &tbl.headers {
        if header.contains('_') && !header.contains(' ') {
            defects.push(
                VisualDefect::from_catalog(
                    catalog,
                    DefectRule {
                        rule_id: FindingId::TableRawHeader,
                        tier: Tier::Ugly,
                        source: RuleSource::Dom,
                        fix: "Replace snake_case column names with human-readable labels and units.",
                    },
                    tbl.selector.clone(),
                    format!("raw identifier header \"{header}\""),
                )
                .in_figure(tbl.figure),
            );
        }
    }
}

/// Executes full `xpv look` inspection and returns the structured `LookReport`.
pub(crate) fn inspect_visual_target(request: &LookRequest) -> Result<LookReport> {
    let catalog = BookCatalog::load_embedded()?;
    let (width, height) = parse_viewport(&request.viewport)?;

    let mut defects = collect_static_defects(&request.target, catalog)?;
    let mut applied_set: BTreeSet<FindingId> = defects.iter().map(|d| d.rule_id).collect();
    let (dom_metrics, screenshot_path) = if request.static_only {
        (None, None)
    } else {
        let (mut metrics, shot_path) = render_target_and_save(request, width, height)?;
        let (dom_defects, dom_applied) = analyze_dom_metrics(&mut metrics, catalog);
        defects.extend(dom_defects);
        applied_set.extend(dom_applied);
        (Some(metrics), Some(shot_path))
    };

    let compare = match (&request.compare, &screenshot_path) {
        (Some(before), Some(after)) => Some(compare_pngs(before, Path::new(after))?),
        _ => None,
    };

    let checklist = request
        .checklist
        .then(|| build_checklist(dom_metrics.as_ref(), catalog));

    sort_defects(&mut defects);
    let summary = summarize_defects(&defects);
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

fn collect_static_defects(target: &str, catalog: &BookCatalog) -> Result<Vec<VisualDefect>> {
    if is_http_url(target) {
        return Ok(Vec::new());
    }
    let path = Path::new(target);
    if !path.is_file() {
        return Ok(Vec::new());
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
            Ok(analyze_python_source(path, &source, catalog))
        }
        Some("ts" | "tsx" | "js" | "jsx") => {
            let source = fs::read_to_string(path).with_context(|| {
                format!("xpv look failed to read source file {}", path.display())
            })?;
            Ok(analyze_typescript_source(path, &source, catalog))
        }
        _ => Ok(Vec::new()),
    }
}

fn render_target_and_save(
    request: &LookRequest,
    width: u32,
    height: u32,
) -> Result<(DomMetrics, String)> {
    let prepared = prepare_target(&request.target)?;
    let rendered = render_and_probe(&prepared.url, width, height, request.theme)?;
    let shot_path = request
        .screenshot
        .clone()
        .unwrap_or_else(|| default_screenshot_path(&request.target));
    ensure_parent_dir(&shot_path)?;
    fs::write(&shot_path, &rendered.png_bytes).with_context(|| {
        format!(
            "xpv look failed to write screenshot {}",
            shot_path.display()
        )
    })?;
    Ok((rendered.metrics, shot_path.display().to_string()))
}

fn build_checklist(dom_metrics: Option<&DomMetrics>, catalog: &BookCatalog) -> Vec<ChecklistItem> {
    let wf = dom_metrics.map_or("charts", |m| {
        if m.table_count > 0 && m.svg_count == 0 && m.canvas_count == 0 {
            "tables"
        } else {
            "charts"
        }
    });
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
        .collect()
}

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
    std::env::temp_dir().join(format!("{stem}.xpv.png"))
}
