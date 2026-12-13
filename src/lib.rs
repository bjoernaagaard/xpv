//! Library root for `xpv`: 19-book presentation catalog, WCAG/CVD/OKLab color science,
//! headless Chrome CDP inspection, Python/TypeScript static checks, starters, and MCP server.

mod ast_py;
mod ast_ts;
mod catalog;
mod cdp;
mod cli;
mod color;
mod compare;
mod facts;
mod harness;
mod init;
mod ir;
mod look;
mod mcp;
mod primitives;
mod report;
mod rules;
mod sidecar;

use anyhow::Result;

/// Parses command-line arguments and runs the requested `xpv` subcommand.
///
/// # Errors
///
/// Returns an error if input files are missing, Chrome CDP probing fails, PNG decoding fails,
/// or serialization/IO fails.
pub fn run_cli() -> Result<std::process::ExitCode> {
    cli::run()
}

#[cfg(test)]
#[path = "../tests/unit/file_url_and_color.rs"]
mod file_url_and_color_tests;
