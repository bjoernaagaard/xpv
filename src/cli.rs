//! Discoverable CLI surface and stdout formatting for `xpv`.

use std::borrow::Cow;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anstyle::{AnsiColor, Style};
use anyhow::{Result, bail};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::catalog::{
    GroupMeta, Profile, ProfileMeta, ProfileSelection, Rule, RuleCatalog, RuleFilter, RuleMode,
    Severity,
};
use crate::init::{bundled_starters, lookup_starter, write_starter_file};
use crate::ir::{DEFAULT_VIEWPORT, Viewport};
use crate::look::inspect_visual_target;
use crate::mcp::{McpOptions, McpTransport, run_mcp_server};
use crate::report::{LookReport, LookRequest, RenderTheme};
use crate::sidecar::{build_sidecar_json, write_sidecar_file};
use crate::target_io::SUPPORTED_TARGETS_HINT;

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

/// Top-level `xpv` command-line interface.
#[derive(Debug, Parser)]
#[command(
    name = "xpv",
    version,
    about = "Stateless, visual-first chart, table, and dashboard inspector for Python, TypeScript, and coding agents",
    long_about = "Inspect rendered charts, tables, dashboards, and source files against xpv's original surface-aware ruleset using headless Chrome DOM/SVG/pixel checks, WCAG/CVD color science, and focused AST rules."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect a chart, table, HTML page, URL, Python/TS file, or PNG screenshot.
    Look(LookArgs),
    /// Browse or look up rules from the embedded original v2 ruleset catalog.
    Rules(RulesArgs),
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
    Rules,
    Init,
    Commands,
    Sidecar,
    Mcp,
}

impl CommandKind {
    const ALL: [Self; 6] = [
        Self::Look,
        Self::Rules,
        Self::Init,
        Self::Commands,
        Self::Sidecar,
        Self::Mcp,
    ];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Rules => "rules",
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
            Self::Rules => "uvx xpv@latest rules non-zero-baseline --format json".into(),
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
    #[arg(help = SUPPORTED_TARGETS_HINT)]
    target: String,
    /// Viewport size as `WIDTHxHEIGHT`.
    #[arg(long, default_value_t)]
    viewport: Viewport,
    /// Color theme hint for rendered pages.
    #[arg(long, value_enum, default_value_t = RenderTheme::Light)]
    theme: RenderTheme,
    /// Surface profile (`auto`, `dashboard`, `publication`, or `table`).
    #[arg(long, value_enum, default_value_t = ProfileSelection::Auto)]
    profile: ProfileSelection,
    /// Path where the captured PNG screenshot should be written.
    #[arg(long)]
    screenshot: Option<PathBuf>,
    /// Optional prior PNG screenshot to compare pixel changes against.
    #[arg(long)]
    compare: Option<PathBuf>,
    /// Optional append-only JSONL session log tracking before/after runs.
    #[arg(long)]
    session: Option<PathBuf>,
    /// Include profile-scoped review checklist rules in output.
    #[arg(long)]
    checklist: bool,
    /// Skip headless browser rendering and run static AST checks only.
    #[arg(long)]
    static_only: bool,
    /// Output format (`text` or `json`).
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
    /// Exit 1 when any defect is at or above this severity, or when no rule could be evaluated.
    #[arg(long, value_enum)]
    fail_on: Option<Severity>,
}

#[derive(Debug, clap::Args)]
struct RulesArgs {
    /// Optional rule id to inspect in detail.
    #[arg(conflicts_with_all = ["search", "severity", "profile", "group", "mode"])]
    id: Option<String>,
    /// Case-insensitive substring filter across rule ids, invariants, and fixes.
    #[arg(long)]
    search: Option<String>,
    /// Filter rules by severity (`error`, `warning`, or `style`).
    #[arg(long, value_enum)]
    severity: Option<Severity>,
    /// Filter rules by surface profile (`dashboard`, `publication`, or `table`).
    #[arg(long, value_enum)]
    profile: Option<Profile>,
    /// Filter rules by group id (e.g. `scale-integrity`, `typography-layout`).
    #[arg(long)]
    group: Option<String>,
    /// Filter rules by enforcement mode (`mechanical`, `hybrid`, or `checklist`).
    #[arg(long, value_enum)]
    mode: Option<RuleMode>,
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
struct RuleListOutput<'a> {
    schema_version: u32,
    profiles: &'a [ProfileMeta],
    groups: &'a [GroupMeta],
    rules: Vec<&'a Rule>,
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
        Command::Rules(args) => handle_rules(&args),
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
        viewport: args.viewport,
        theme: args.theme,
        profile: args.profile,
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
        .filter(|d| d.severity.at_least(threshold))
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
                "{header}xpv look{header:#} {} ({}, {}, {}) — {} error, {} warning, {} style",
                report.target.replace(char::is_control, ""),
                report.viewport,
                report.theme.as_str(),
                report.profile.as_str(),
                report.summary.error,
                report.summary.warning,
                report.summary.style
            )?;
            if let Some(shot) = &report.screenshot_path {
                writeln!(out, "  screenshot: {}", shot.replace(char::is_control, ""))?;
            }
            for error in &report.probe_errors {
                writeln!(
                    out,
                    "  probe error: {}",
                    error.replace(char::is_control, "")
                )?;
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
                let color = match defect.severity {
                    Severity::Error => AnsiColor::Red,
                    Severity::Warning => AnsiColor::Yellow,
                    Severity::Style => AnsiColor::Blue,
                };
                let badge = Style::new().bold().fg_color(Some(color.into()));
                let std_suffix = if defect.standards.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", defect.standards.join(", "))
                };
                writeln!(
                    out,
                    "  {badge}[{:7}]{badge:#} {} ({}) — {}{std_suffix}",
                    defect.severity.as_str(),
                    defect.rule_id,
                    defect.location.replace(char::is_control, ""),
                    defect.measured.replace(char::is_control, ""),
                )?;
                writeln!(out, "            fix: {}", defect.fix)?;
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
                "{bold}xpv {}{bold:#} — visual-first chart, table, and dashboard inspector",
                env!("CARGO_PKG_VERSION")
            )?;
            for spec in command_specs() {
                writeln!(out, "  {:10} {}", spec.name, spec.summary)?;
            }
        }
    }
    Ok(())
}

fn handle_rules(args: &RulesArgs) -> Result<()> {
    let catalog = RuleCatalog::load_embedded()?;
    let format = args.format;
    if let Some(id) = &args.id {
        return emit_rule_lookup(catalog, id, format);
    }
    emit_rule_list(
        catalog,
        RuleFilter {
            profile: args.profile,
            severity: args.severity,
            group: args.group.as_deref(),
            mode: args.mode,
            query: args.search.as_deref(),
        },
        format,
    )
}

fn emit_rule_lookup(catalog: &RuleCatalog, id: &str, format: OutputFormat) -> Result<()> {
    let mut out = anstream::stdout().lock();
    if let Some(rule) = catalog.find_rule(id) {
        return emit_single_rule(&mut out, rule, format);
    }
    bail!("xpv unknown rule id '{id}'. Run `xpv rules` to list all rules.")
}

fn emit_single_rule(out: &mut impl Write, rule: &Rule, format: OutputFormat) -> Result<()> {
    match format {
        OutputFormat::Json => write_pretty_json(out, rule)?,
        OutputFormat::Text => {
            let bold = Style::new().bold();
            let profiles: Vec<&str> = rule.profiles.iter().map(|p| p.as_str()).collect();
            writeln!(
                out,
                "{bold}{}{bold:#} [{} | {} | {}] — {}",
                rule.id,
                rule.severity.as_str(),
                rule.mode.as_str(),
                profiles.join(", "),
                rule.invariant
            )?;
            writeln!(out, "  why:     {}", rule.why)?;
            writeln!(out, "  measure: {}", rule.measure)?;
            writeln!(out, "  fix:     {}", rule.fix)?;
            if !rule.standards.is_empty() {
                writeln!(out, "  standards: {}", rule.standards.join(", "))?;
            }
        }
    }
    Ok(())
}

fn emit_rule_list(
    catalog: &RuleCatalog,
    filter: RuleFilter<'_>,
    format: OutputFormat,
) -> Result<()> {
    let mut out = anstream::stdout().lock();
    let filtered = catalog.filter_rules(filter);
    match format {
        OutputFormat::Json => {
            let payload = RuleListOutput {
                schema_version: catalog.schema_version,
                profiles: &catalog.profiles,
                groups: &catalog.groups,
                rules: filtered,
            };
            write_pretty_json(&mut out, &payload)?;
        }
        OutputFormat::Text => {
            writeln!(
                out,
                "xpv rules catalog (v{}): {} groups, {} matching rules",
                catalog.schema_version,
                catalog.groups.len(),
                filtered.len()
            )?;
            for rule in filtered {
                writeln!(
                    out,
                    "  [{:7}] {:34} {}",
                    rule.severity.as_str(),
                    rule.id,
                    rule.invariant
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
