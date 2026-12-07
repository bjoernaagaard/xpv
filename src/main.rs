//! Entrypoint for the `xpv` visual-first presentation inspector.

use anyhow::{Result, bail};
use clap::Parser as _;

use xpv::cli::{Cli, Command, run_book, run_commands};
use xpv::look::run_look;

fn main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Commands(args) => run_commands(args),
        Command::Book(args) => run_book(args),
        Command::Look(args) => run_look(args),
        Command::Init(_) => bail!("`xpv init` is not implemented yet"),
        Command::Sidecar(_) => bail!("`xpv sidecar` is not implemented yet"),
        Command::Mcp => bail!("`xpv mcp` is not implemented yet"),
    }
}
