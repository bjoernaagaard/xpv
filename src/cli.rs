//! Discoverable CLI surface for `xpv`.

use std::io::Write as _;
use std::path::PathBuf;

use anstyle::{AnsiColor, Style};
use anyhow::{Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::catalog::{Catalog, Tier};

/// Output format for every `xpv` command.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
}

/// Target color theme passed to headless rendering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// Top-level `xpv` command-line interface.
#[derive(Debug, Parser)]
#[command(
    name = "xpv",
    version,
    about = "Stateless, visual-first 19-book chart, table, and view inspector for Python, TypeScript, and coding agents",
    long_about = "Inspect rendered charts, tables, dashboards, and source files (.py, .tsx, .ts, .html, http://, .png) against 19 visualization and typography books using headless Chrome DOM/SVG/pixel checks and focused AST rules."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

/// Subcommands supported by `xpv`.
#[derive(Debug, Subcommand)]
pub enum Command {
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
    /// Run the stdio JSON-RPC 2.0 MCP server (`look_inspect`, `look_compare`, `book_rule`).
    Mcp,
}

/// Arguments for `xpv look`.
#[derive(Debug, clap::Args)]
pub struct LookArgs {
    /// File path (.html, .py, .tsx, .ts, .jsx, .png) or http(s):// URL to inspect.
    pub target: String,
    /// Viewport size as `WIDTHxHEIGHT` (default: 1280x720).
    #[arg(long, default_value = "1280x720")]
    pub viewport: String,
    /// Color theme hint for rendered pages.
    #[arg(long, value_enum, default_value_t = Theme::Light)]
    pub theme: Theme,
    /// Path where the captured PNG screenshot should be written.
    #[arg(long)]
    pub screenshot: Option<PathBuf>,
    /// Optional prior PNG screenshot to compare pixel changes against.
    #[arg(long)]
    pub compare: Option<PathBuf>,
    /// Optional append-only JSONL session log tracking before/after runs.
    #[arg(long)]
    pub session: Option<PathBuf>,
    /// Include 19-book judgment review checklist questions in output.
    #[arg(long)]
    pub checklist: bool,
    /// Skip headless browser rendering and run static AST checks only.
    #[arg(long)]
    pub static_only: bool,
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

/// Arguments for `xpv book`.
#[derive(Debug, clap::Args)]
pub struct BookArgs {
    /// Optional rule id, finding id, or book key to inspect in detail.
    pub id: Option<String>,
    /// Case-insensitive substring filter across rule ids, principles, and text.
    #[arg(long)]
    pub search: Option<String>,
    /// Filter rules by Wilke severity tier.
    #[arg(long, value_enum)]
    pub tier: Option<Tier>,
    /// Filter rules by workflow (`charts`, `tables`, or `views`).
    #[arg(long)]
    pub workflow: Option<String>,
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

/// Arguments for `xpv init`.
#[derive(Debug, clap::Args)]
pub struct InitArgs {
    /// Target language (`py` or `ts`).
    #[arg(long)]
    pub lang: Option<String>,
    /// Target library (e.g. `recharts`, `observable-plot`, `echarts`, `tanstack-table`, `ag-grid`, `plotly`, `altair`, `great-tables`).
    #[arg(long)]
    pub lib: Option<String>,
    /// Output file path (prints to stdout when omitted).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// List all supported starter libraries.
    #[arg(long)]
    pub list: bool,
}

/// Arguments for `xpv commands`.
#[derive(Debug, clap::Args)]
pub struct CommandsArgs {
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

/// Arguments for `xpv sidecar`.
#[derive(Debug, clap::Args)]
pub struct SidecarArgs {
    /// Output path for the `schema_version` 2 sidecar JSON file (prints to stdout if omitted).
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
struct CommandSpec {
    name: &'static str,
    summary: &'static str,
    flags: &'static [&'static str],
    example: &'static str,
}

/// Runs `xpv commands`.
pub fn run_commands(args: &CommandsArgs) -> Result<()> {
    let specs = vec![
        CommandSpec {
            name: "look",
            summary: "Inspect rendered chart/table/view via headless Chrome CDP and Python/TS AST rules",
            flags: &[
                "--viewport",
                "--theme",
                "--screenshot",
                "--compare",
                "--session",
                "--checklist",
                "--static-only",
                "--format",
            ],
            example: "xpv look chart.py --viewport 1280x720 --format json",
        },
        CommandSpec {
            name: "book",
            summary: "Inspect the embedded 19-book visualization and typography rule catalog",
            flags: &["--search", "--tier", "--workflow", "--format"],
            example: "xpv book zero-baseline --format json",
        },
        CommandSpec {
            name: "init",
            summary: "Generate a clean, passing starter for Python or TypeScript visualization libraries",
            flags: &["--lang", "--lib", "--out", "--list"],
            example: "xpv init --lang ts --lib recharts --out Chart.tsx",
        },
        CommandSpec {
            name: "commands",
            summary: "Emit machine-readable CLI capability manifest for coding agents",
            flags: &["--format"],
            example: "xpv commands --format json",
        },
        CommandSpec {
            name: "sidecar",
            summary: "Export schema_version 2 sidecar index JSON for xpd find --index",
            flags: &["--out"],
            example: "xpv sidecar --out ~/.local/share/xpd/indexes.d/xpv.json",
        },
        CommandSpec {
            name: "mcp",
            summary: "Run stdio JSON-RPC 2.0 MCP server exposing look_inspect, look_compare, and book_rule",
            flags: &[],
            example: "xpv mcp",
        },
    ];
    let mut out = anstream::stdout().lock();
    match args.format {
        OutputFormat::Json => {
            let payload = serde_json::json!({
                "schema_version": 1,
                "name": "xpv",
                "version": env!("CARGO_PKG_VERSION"),
                "commands": specs,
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
            for spec in specs {
                writeln!(out, "  {:10} {}", spec.name, spec.summary)?;
            }
        }
    }
    Ok(())
}

/// Runs `xpv book`.
pub fn run_book(args: &BookArgs) -> Result<()> {
    let catalog = Catalog::load()?;
    let mut out = anstream::stdout().lock();
    if let Some(id) = &args.id {
        if let Some(rule) = catalog.find_rule(id) {
            match args.format {
                OutputFormat::Json => {
                    writeln!(out, "{}", serde_json::to_string_pretty(rule)?)?;
                }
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
            return Ok(());
        }
        if let Some(book) = catalog.books.get(id) {
            match args.format {
                OutputFormat::Json => {
                    writeln!(out, "{}", serde_json::to_string_pretty(book)?)?;
                }
                OutputFormat::Text => {
                    writeln!(out, "{} — {}", book.short, book.title)?;
                }
            }
            return Ok(());
        }
        bail!("unknown rule, finding, or book id '{id}'. Run `xpv book` to list all rules.");
    }

    let filtered =
        catalog.filter_rules(args.workflow.as_deref(), args.tier, args.search.as_deref());
    match args.format {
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
