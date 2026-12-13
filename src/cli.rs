//! Discoverable CLI surface and stdout formatting for `xpv`.
//!
//! Strictly sits at the top of the module dependency graph; no domain module imports `cli`.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anstyle::{AnsiColor, Style};
use anyhow::{Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::catalog::{BookCatalog, Rule, Tier};
use crate::init::{bundled_starters, find_starter, write_starter_file};
use crate::look::inspect_visual_target;
use crate::mcp::{McpOptions, McpTransport, run_mcp_server};
use crate::report::{LookReport, LookRequest, OutputFormat, RenderTheme};
use crate::sidecar::{build_sidecar_json, write_sidecar_file};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliFormat {
    #[default]
    Text,
    Json,
}

impl From<CliFormat> for OutputFormat {
    fn from(value: CliFormat) -> Self {
        match value {
            CliFormat::Text => Self::Text,
            CliFormat::Json => Self::Json,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum CliTheme {
    #[default]
    Light,
    Dark,
}

impl From<CliTheme> for RenderTheme {
    fn from(value: CliTheme) -> Self {
        match value {
            CliTheme::Light => Self::Light,
            CliTheme::Dark => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum CliTier {
    Wrong,
    Bad,
    Ugly,
}

impl From<CliTier> for Tier {
    fn from(value: CliTier) -> Self {
        match value {
            CliTier::Wrong => Self::Wrong,
            CliTier::Bad => Self::Bad,
            CliTier::Ugly => Self::Ugly,
        }
    }
}

/// Top-level `xpv` command-line interface.
#[derive(Debug, Parser)]
#[command(
    name = "xpv",
    version,
    about = "Stateless, visual-first 19-book chart, table, and view inspector for Python, TypeScript, and coding agents",
    long_about = "Inspect rendered charts, tables, dashboards, and source files (.py, .tsx, .ts, .html, http://, .png) against 19 visualization and typography books using headless Chrome DOM/SVG/pixel checks and focused AST rules."
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect a chart, table, HTML page, URL, Python/TS file, or PNG screenshot.
    Look(LookArgs),
    /// Browse or look up rules and citations from the embedded 19-book catalog.
    Book(BookArgs),
    /// Scaffold a clean, passing chart or table starter for Python or TypeScript.
    Init(InitArgs),
    /// Print machine-readable CLI capabilities for coding agents.
    Commands(CommandsArgs),
    /// Export a `schema_version` 2 sidecar index JSON for `xpd find --index`.
    Sidecar(SidecarArgs),
    /// Run the MCP 2026-07-28 server over stdio or opt-in Streamable HTTP.
    Mcp(McpArgs),
}

#[derive(Debug, clap::Args)]
struct McpArgs {
    /// Project root directory bounding all local file reads and writes.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Wire transport (`stdio` or `http` Streamable HTTP).
    #[arg(long, value_enum, default_value_t = McpTransport::Stdio)]
    transport: McpTransport,
    /// Bind address for `--transport http` (non-loopback requires `XPV_MCP_AUTH_TOKEN`).
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    /// Listen port for `--transport http`.
    #[arg(long, default_value_t = 8000)]
    port: u16,
}

#[derive(Debug, clap::Args)]
struct LookArgs {
    /// File path (.html, .py, .tsx, .ts, .jsx, .png) or http(s):// URL to inspect.
    target: String,
    /// Viewport size as `WIDTHxHEIGHT` (default: 1280x720).
    #[arg(long, default_value = "1280x720")]
    viewport: String,
    /// Color theme hint for rendered pages.
    #[arg(long, value_enum, default_value_t = CliTheme::Light)]
    theme: CliTheme,
    /// Path where the captured PNG screenshot should be written.
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Optional prior PNG screenshot to compare pixel changes against.
    #[arg(long)]
    compare: Option<PathBuf>,
    /// Optional append-only JSONL session log tracking before/after runs.
    #[arg(long)]
    session: Option<PathBuf>,
    /// Include 19-book judgment review checklist questions in output.
    #[arg(long)]
    checklist: bool,
    /// Skip headless browser rendering and run static AST checks only.
    #[arg(long)]
    static_only: bool,
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = CliFormat::Text)]
    format: CliFormat,
    /// Exit 1 when any defect is at or above this tier, or when no rule could be evaluated.
    #[arg(long, value_enum)]
    fail_on: Option<CliTier>,
}

#[derive(Debug, clap::Args)]
struct BookArgs {
    /// Optional rule id, finding id, or book key to inspect in detail.
    id: Option<String>,
    /// Case-insensitive substring filter across rule ids, principles, and text.
    #[arg(long)]
    search: Option<String>,
    /// Filter rules by Wilke severity tier.
    #[arg(long, value_enum)]
    tier: Option<CliTier>,
    /// Filter rules by workflow (`charts`, `tables`, or `views`).
    #[arg(long)]
    workflow: Option<String>,
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = CliFormat::Text)]
    format: CliFormat,
}

#[derive(Debug, clap::Args)]
struct InitArgs {
    /// Target language (`py` or `ts`).
    #[arg(long)]
    lang: Option<String>,
    /// Target library (e.g. `recharts`, `observable-plot`, `echarts`, `uplot`, `plotly`, `tanstack-table`, `ag-grid`, `altair`, `great-tables`).
    #[arg(long)]
    lib: Option<String>,
    /// Output file path (prints to stdout when omitted).
    #[arg(long)]
    out: Option<PathBuf>,
    /// List all supported starter libraries.
    #[arg(long)]
    list: bool,
}

#[derive(Debug, clap::Args)]
struct CommandsArgs {
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = CliFormat::Text)]
    format: CliFormat,
}

#[derive(Debug, clap::Args)]
struct SidecarArgs {
    /// Output path for the `schema_version` 2 sidecar JSON file (prints to stdout if omitted).
    #[arg(long)]
    out: Option<PathBuf>,
}

/// One machine-readable command entry, derived from the clap definition so flags never drift.
#[derive(Debug, Serialize)]
struct CommandSpec {
    name: String,
    summary: String,
    flags: Vec<String>,
    example: &'static str,
}

const fn command_example(name: &str) -> &'static str {
    match name.as_bytes() {
        b"look" => "uvx xpv@latest look chart.py --viewport 1280x720 --format json",
        b"book" => "uvx xpv@latest book zero-baseline --format json",
        b"init" => "uvx xpv@latest init --lang ts --lib recharts --out Chart.tsx",
        b"commands" => "uvx xpv@latest commands --format json",
        b"sidecar" => "uvx xpv@latest sidecar --out ~/.local/share/xpd/indexes.d/xpv.json",
        b"mcp" => "uvx xpv@latest mcp --root .",
        _ => "uvx xpv@latest --help",
    }
}

fn command_specs() -> Vec<CommandSpec> {
    Cli::command()
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .map(|sub| CommandSpec {
            name: sub.get_name().to_owned(),
            summary: sub
                .get_about()
                .map_or_default(|about| about.to_string().trim_end_matches('.').to_owned()),
            flags: sub
                .get_arguments()
                .filter_map(clap::Arg::get_long)
                .filter(|long| !matches!(*long, "help" | "version"))
                .map(|long| format!("--{long}"))
                .collect(),
            example: command_example(sub.get_name()),
        })
        .collect()
}

/// Parses CLI arguments and dispatches the selected `xpv` subcommand.
pub(crate) fn run() -> Result<ExitCode> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Look(args) => return handle_look(args),
        Command::Book(args) => handle_book(args),
        Command::Init(args) => handle_init(args),
        Command::Commands(args) => handle_commands(args),
        Command::Sidecar(args) => handle_sidecar(args),
        Command::Mcp(args) => handle_mcp(args),
    }?;
    Ok(ExitCode::SUCCESS)
}

fn handle_mcp(args: &McpArgs) -> Result<()> {
    let (policy, options) = McpOptions::resolve(
        args.root.clone(),
        args.transport,
        args.host.clone(),
        args.port,
    )?;
    run_mcp_server(policy, options)
}

fn handle_look(args: &LookArgs) -> Result<ExitCode> {
    let request = LookRequest {
        target: args.target.clone(),
        viewport: args.viewport.clone(),
        theme: args.theme.into(),
        screenshot: args.screenshot.clone(),
        compare: args.compare.clone(),
        session: args.session.clone(),
        checklist: args.checklist,
        static_only: args.static_only,
    };
    let report = inspect_visual_target(&request)?;
    emit_look_report(&report, args.format.into())?;
    let Some(threshold) = args.fail_on.map(Tier::from) else {
        return Ok(ExitCode::SUCCESS);
    };
    let failing = report
        .defects
        .iter()
        .filter(|d| d.tier <= threshold)
        .count();
    let reason = if report.summary.evaluated {
        (failing > 0).then(|| format!("{failing} defect(s) at or above `{}`", threshold.as_str()))
    } else {
        Some("target not evaluated (no rule applied to the inspected surface)".to_owned())
    };
    Ok(reason.map_or(ExitCode::SUCCESS, |reason| {
        let _ = writeln!(anstream::stderr(), "xpv look: gate failed: {reason}");
        ExitCode::FAILURE
    }))
}

fn emit_look_report(report: &LookReport, format: OutputFormat) -> Result<()> {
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
                report.theme.as_str(),
                report.summary.wrong,
                report.summary.bad,
                report.summary.ugly
            )?;
            if let Some(shot) = &report.screenshot_path {
                writeln!(out, "  screenshot: {shot}")?;
            }
            if !report.summary.evaluated {
                writeln!(
                    out,
                    "  not evaluated: no rule applied to the {} (static rules applied: {})",
                    if report.dom_metrics.is_some() {
                        "rendered page"
                    } else {
                        "source"
                    },
                    report.summary.applied
                )?;
            }
            for defect in &report.defects {
                let color = match defect.tier {
                    Tier::Wrong => AnsiColor::Red,
                    Tier::Bad => AnsiColor::Yellow,
                    Tier::Ugly => AnsiColor::Blue,
                };
                let badge = Style::new().bold().fg_color(Some(color.into()));
                writeln!(
                    out,
                    "  {badge}[{:5}]{reset} {} ({}) — {} [{}]",
                    defect.tier.as_str(),
                    defect.rule_id,
                    defect.location,
                    defect.measured,
                    defect.citation
                )?;
                writeln!(out, "          fix: {}", defect.fix)?;
            }
        }
    }
    Ok(())
}

fn handle_commands(args: &CommandsArgs) -> Result<()> {
    let mut out = anstream::stdout().lock();
    match OutputFormat::from(args.format) {
        OutputFormat::Json => {
            let payload = serde_json::json!({
                "schema_version": 1,
                "name": "xpv",
                "version": env!("CARGO_PKG_VERSION"),
                "commands": command_specs(),
            });
            writeln!(out, "{}", serde_json::to_string_pretty(&payload)?)?;
        }
        OutputFormat::Text => {
            let bold = Style::new().bold().fg_color(Some(AnsiColor::Cyan.into()));
            let reset = Style::new();
            writeln!(
                out,
                "{bold}xpv {}{reset} — visual-first 19-book presentation inspector",
                env!("CARGO_PKG_VERSION")
            )?;
            for spec in command_specs() {
                writeln!(out, "  {:10} {}", spec.name, spec.summary)?;
            }
        }
    }
    Ok(())
}

fn handle_book(args: &BookArgs) -> Result<()> {
    let catalog = BookCatalog::load_embedded()?;
    let format: OutputFormat = args.format.into();
    if let Some(id) = &args.id {
        return emit_book_lookup(catalog, id, format);
    }
    emit_book_list(
        catalog,
        args.workflow.as_deref(),
        args.tier.map(Into::into),
        args.search.as_deref(),
        format,
    )
}

fn emit_book_lookup(catalog: &BookCatalog, id: &str, format: OutputFormat) -> Result<()> {
    let mut out = anstream::stdout().lock();
    if let Some(rule) = catalog.find_rule(id) {
        return emit_single_rule(&mut out, catalog, rule, format);
    }
    if let Some(book) = catalog.books.get(id) {
        match format {
            OutputFormat::Json => writeln!(out, "{}", serde_json::to_string_pretty(book)?)?,
            OutputFormat::Text => writeln!(out, "{} — {}", book.short, book.title)?,
        }
        return Ok(());
    }
    bail!("xpv unknown rule, finding, or book id '{id}'. Run `xpv book` to list all rules.")
}

fn emit_single_rule(
    out: &mut impl Write,
    catalog: &BookCatalog,
    rule: &Rule,
    format: OutputFormat,
) -> Result<()> {
    match format {
        OutputFormat::Json => writeln!(out, "{}", serde_json::to_string_pretty(rule)?)?,
        OutputFormat::Text => {
            let bold = Style::new().bold();
            let reset = Style::new();
            writeln!(
                out,
                "{bold}{}{reset} [{}] — {}",
                rule.id,
                rule.tier.as_str(),
                rule.principle
            )?;
            writeln!(out, "{}", rule.text)?;
            for src in &rule.sources {
                writeln!(
                    out,
                    "  - {} ({}): \"{}\"",
                    catalog.format_source(src),
                    src.chapter,
                    src.quote
                )?;
            }
        }
    }
    Ok(())
}

fn emit_book_list(
    catalog: &BookCatalog,
    workflow: Option<&str>,
    tier: Option<Tier>,
    search: Option<&str>,
    format: OutputFormat,
) -> Result<()> {
    let mut out = anstream::stdout().lock();
    let filtered = catalog.filter_rules(workflow, tier, search);
    match format {
        OutputFormat::Json => {
            let payload = serde_json::json!({
                "schema_version": 1,
                "books": catalog.books,
                "groups": catalog.groups,
                "rules": filtered,
                "findings": catalog.findings,
            });
            writeln!(out, "{}", serde_json::to_string_pretty(&payload)?)?;
        }
        OutputFormat::Text => {
            writeln!(
                out,
                "19-book catalog: {} books, {} matching rules",
                catalog.books.len(),
                filtered.len()
            )?;
            for rule in filtered {
                writeln!(
                    out,
                    "  [{:5}] {:32} {} ({})",
                    rule.tier.as_str(),
                    rule.id,
                    rule.principle,
                    catalog.short_citation(&rule.id)
                )?;
            }
        }
    }
    Ok(())
}

fn handle_init(args: &InitArgs) -> Result<()> {
    let mut out = anstream::stdout().lock();
    if args.list {
        for starter in bundled_starters() {
            writeln!(
                out,
                "  {:3} {:16} {}",
                starter.lang, starter.lib, starter.summary
            )?;
        }
        return Ok(());
    }
    let starter = find_starter(args.lang.as_deref(), args.lib.as_deref())?;
    if let Some(path) = &args.out {
        write_starter_file(starter, path)?;
        writeln!(
            out,
            "wrote {}/{} starter to {}",
            starter.lang,
            starter.lib,
            path.display()
        )?;
    } else {
        write!(out, "{}", starter.body)?;
    }
    Ok(())
}

fn handle_sidecar(args: &SidecarArgs) -> Result<()> {
    if let Some(path) = &args.out {
        write_sidecar_file(path)?;
    } else {
        let mut out = anstream::stdout().lock();
        writeln!(out, "{}", build_sidecar_json()?)?;
    }
    Ok(())
}
