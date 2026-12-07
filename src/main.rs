//! Entrypoint for the `xpv` visual-first presentation inspector.

use anyhow::Result;
use clap::Parser as _;

use xpv::cli::{Cli, Command, run_book, run_commands};
use xpv::init::run_init;
use xpv::look::run_look;
use xpv::mcp::run_mcp;
use xpv::sidecar::run_sidecar;

fn main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Commands(args) => run_commands(args),
        Command::Book(args) => run_book(args),
        Command::Look(args) => run_look(args),
        Command::Init(args) => run_init(args),
        Command::Sidecar(args) => run_sidecar(args),
        Command::Mcp => run_mcp(),
    }
}
