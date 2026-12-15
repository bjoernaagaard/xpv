//! Discoverable CLI surface and stdout formatting for `xpv`.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anstyle::{AnsiColor, Style};
use anyhow::{Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::catalog::{BookCatalog, BookMeta, FindingMeta, GroupMeta, Rule, Tier, Workflow};
use crate::init::{bundled_starters, lookup_starter, write_starter_file};
use crate::ir::{DEFAULT_VIEWPORT, Viewport};
use crate::look::inspect_visual_target;
use crate::mcp::{McpOptions, McpTransport, run_mcp_server};
use crate::report::{LookReport, LookRequest, RenderTheme};
use crate::sidecar::{build_sidecar_json, write_sidecar_file};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum OutputFormat {
    #[default]
    Text,
    Json,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum StarterLang {
    Py,
    Ts,
}

impl StarterLang {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Py => "py",
            Self::Ts => "ts",
        }
    }
}

impl ValueEnum for Tier {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Wrong, Self::Bad, Self::Ugly]
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(self.as_str().into())
    }
}

impl ValueEnum for RenderTheme {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Light, Self::Dark]
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(self.as_str().into())
    }
}

impl ValueEnum for Workflow {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::Charts, Self::Tables, Self::Views]
    }

    fn to_possible_value(&self) -> Option<clap::builder::PossibleValue> {
        Some(self.as_str().into())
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
struct Cli {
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

#[derive(Debug, Clone, Copy)]
enum CommandKind {
    Look,
    Book,
    Init,
    Commands,
    Sidecar,
    Mcp,
}

impl CommandKind {
    const ALL: [Self; 6] = [
        Self::Look,
        Self::Book,
        Self::Init,
        Self::Commands,
        Self::Sidecar,
        Self::Mcp,
    ];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Book => "book",
            Self::Init => "init",
            Self::Commands => "commands",
            Self::Sidecar => "sidecar",
            Self::Mcp => "mcp",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    fn example(self) -> Cow<'static, str> {
        match self {
            Self::Look => {
                format!("uvx xpv@latest look chart.py --viewport {DEFAULT_VIEWPORT} --format json")
                    .into()
            }
            Self::Book => "uvx xpv@latest book zero-baseline --format json".into(),
            Self::Init => "uvx xpv@latest init --lang ts --lib recharts --out Chart.tsx".into(),
            Self::Commands => "uvx xpv@latest commands --format json".into(),
            Self::Sidecar => {
                "uvx xpv@latest sidecar --out ~/.local/share/xpd/indexes.d/xpv.json".into()
            }
            Self::Mcp => "uvx xpv@latest mcp --root .".into(),
        }
    }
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
    /// File path (.html, .py, .tsx, .ts, .jsx, .mjs, .png) or http(s):// URL to inspect.
    target: String,
    /// Viewport size as `WIDTHxHEIGHT`.
    #[arg(long, default_value_t)]
    viewport: Viewport,
    /// Color theme hint for rendered pages.
    #[arg(long, value_enum, default_value_t = RenderTheme::Light)]
    theme: RenderTheme,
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
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
    /// Exit 1 when any defect is at or above this tier, or when no rule could be evaluated.
    #[arg(long, value_enum)]
    fail_on: Option<Tier>,
}

#[derive(Debug, clap::Args)]
struct BookArgs {
    /// Optional rule id, finding id, or book key to inspect in detail.
    #[arg(conflicts_with_all = ["search", "tier", "workflow"])]
    id: Option<String>,
    /// Case-insensitive substring filter across rule ids, principles, and text.
    #[arg(long)]
    search: Option<String>,
    /// Filter rules by Wilke severity tier.
    #[arg(long, value_enum)]
    tier: Option<Tier>,
    /// Filter rules by workflow (`charts`, `tables`, or `views`).
    #[arg(long, value_enum)]
    workflow: Option<Workflow>,
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}

#[derive(Debug, clap::Args)]
struct InitArgs {
    /// Target language (`py` or `ts`).
    #[arg(
        long,
        value_enum,
        required_unless_present = "list",
        conflicts_with = "list"
    )]
    lang: Option<StarterLang>,
    /// Target library (e.g. `recharts`, `observable-plot`, `echarts`, `uplot`, `plotly`, `tanstack-table`, `ag-grid`, `altair`, `great-tables`).
    #[arg(long, required_unless_present = "list", conflicts_with = "list")]
    lib: Option<String>,
    /// Output file path (prints to stdout when omitted).
    #[arg(long, conflicts_with = "list")]
    out: Option<PathBuf>,
    /// List all supported starter libraries.
    #[arg(long)]
    list: bool,
}

#[derive(Debug, clap::Args)]
struct CommandsArgs {
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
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
    example: Cow<'static, str>,
}

#[derive(Debug, Serialize)]
struct CommandsOutput {
    schema_version: u32,
    name: &'static str,
    version: &'static str,
    commands: Vec<CommandSpec>,
}

#[derive(Debug, Serialize)]
struct BookListOutput<'a> {
    schema_version: u32,
    books: &'a BTreeMap<String, BookMeta>,
    groups: &'a [GroupMeta],
    rules: Vec<&'a Rule>,
    findings: &'a [FindingMeta],
}

fn write_pretty_json(out: &mut impl Write, value: &impl Serialize) -> Result<()> {
    serde_json::to_writer_pretty(&mut *out, value)?;
    writeln!(out)?;
    Ok(())
}

fn command_specs() -> Vec<CommandSpec> {
    Cli::command()
        .get_subcommands()
        .filter(|sub| sub.get_name() != "help")
        .map(|sub| {
            let kind = CommandKind::from_name(sub.get_name())
                .expect("every CLI subcommand must have a CommandKind entry");
            CommandSpec {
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
                example: kind.example(),
            }
        })
        .collect()
}

/// Parses CLI arguments and dispatches the selected `xpv` subcommand.
pub(crate) fn run() -> Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Command::Look(args) => return handle_look(args),
        Command::Book(args) => handle_book(&args),
        Command::Init(args) => handle_init(&args),
        Command::Commands(args) => handle_commands(&args),
        Command::Sidecar(args) => handle_sidecar(&args),
        Command::Mcp(args) => handle_mcp(args),
    }?;
    Ok(ExitCode::SUCCESS)
}

fn handle_mcp(args: McpArgs) -> Result<()> {
    let (policy, options) = McpOptions::resolve(args.root, args.transport, args.host, args.port)?;
    run_mcp_server(policy, options)
}

fn handle_look(args: LookArgs) -> Result<ExitCode> {
    let request = LookRequest {
        target: args.target,
        viewport: args.viewport.to_string(),
        theme: args.theme,
        screenshot: args.screenshot,
        compare: args.compare,
        session: args.session,
        checklist: args.checklist,
        static_only: args.static_only,
    };
    let report = inspect_visual_target(request)?;
    emit_look_report(&report, args.format)?;
    let Some(threshold) = args.fail_on else {
        return Ok(ExitCode::SUCCESS);
    };
    let failing = report
        .defects
        .iter()
        .filter(|d| d.tier.at_least(threshold))
        .count();
    let reason = match (failing > 0, report.summary.evaluated) {
        (true, true) => Some(format!(
            "{failing} defect(s) at or above `{}`",
            threshold.as_str()
        )),
        (true, false) => Some(format!(
            "{failing} defect(s) at or above `{}` (rendered surface not evaluated)",
            threshold.as_str()
        )),
        (false, false) => {
            Some("target not evaluated (no rule applied to the inspected surface)".to_owned())
        }
        (false, true) => None,
    };
    Ok(reason.map_or(ExitCode::SUCCESS, |reason| {
        let _ = writeln!(anstream::stderr(), "xpv look: gate failed: {reason}");
        ExitCode::FAILURE
    }))
}

fn emit_look_report(report: &LookReport, format: OutputFormat) -> Result<()> {
    let mut out = anstream::stdout().lock();
    match format {
        OutputFormat::Json => write_pretty_json(&mut out, report)?,
        OutputFormat::Text => {
            let header = Style::new().bold().fg_color(Some(AnsiColor::Cyan.into()));
            writeln!(
                out,
                "{header}xpv look{header:#} {} ({}, {}) — {} wrong, {} bad, {} ugly",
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
                if report.dom_metrics.is_some() {
                    writeln!(
                        out,
                        "  not evaluated: no rule applied to the rendered page (static rules applied: {})",
                        report.summary.applied
                    )?;
                } else {
                    writeln!(out, "  not evaluated: no static rule applied to the source")?;
                }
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
                    "  {badge}[{:5}]{badge:#} {} ({}) — {} [{}]",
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
    match args.format {
        OutputFormat::Json => {
            let payload = CommandsOutput {
                schema_version: 1,
                name: "xpv",
                version: env!("CARGO_PKG_VERSION"),
                commands: command_specs(),
            };
            write_pretty_json(&mut out, &payload)?;
        }
        OutputFormat::Text => {
            let bold = Style::new().bold().fg_color(Some(AnsiColor::Cyan.into()));
            writeln!(
                out,
                "{bold}xpv {}{bold:#} — visual-first 19-book presentation inspector",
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
    let format = args.format;
    if let Some(id) = &args.id {
        return emit_book_lookup(catalog, id, format);
    }
    emit_book_list(
        catalog,
        args.workflow.map(Workflow::as_str),
        args.tier,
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
            OutputFormat::Json => write_pretty_json(&mut out, book)?,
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
        OutputFormat::Json => write_pretty_json(out, rule)?,
        OutputFormat::Text => {
            let bold = Style::new().bold();
            writeln!(
                out,
                "{bold}{}{bold:#} [{}] — {}",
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
            let payload = BookListOutput {
                schema_version: 1,
                books: &catalog.books,
                groups: &catalog.groups,
                rules: filtered,
                findings: &catalog.findings,
            };
            write_pretty_json(&mut out, &payload)?;
        }
        OutputFormat::Text => {
            let book_count = catalog.books.len();
            writeln!(
                out,
                "{book_count}-book catalog: {book_count} books, {} matching rules",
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
    let lang = args
        .lang
        .expect("clap requires --lang unless --list is passed");
    let lib = args
        .lib
        .as_deref()
        .expect("clap requires --lib unless --list is passed");
    let starter = lookup_starter(lang.as_str(), lib)?;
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

#[cfg(test)]
mod tests {
    use super::{Cli, CommandKind};
    use clap::CommandFactory as _;

    #[test]
    fn command_manifest_matches_clap_subcommands() {
        let cli = Cli::command();
        let mut names: Vec<_> = cli.get_subcommands().map(clap::Command::get_name).collect();
        let mut kinds = CommandKind::ALL.map(CommandKind::as_str);
        names.sort_unstable();
        kinds.sort_unstable();
        assert_eq!(
            names, kinds,
            "each subcommand must appear exactly once in the command manifest"
        );
    }
}
