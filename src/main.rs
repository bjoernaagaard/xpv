//! Entrypoint for the `xpv` visual-first presentation inspector.

use anyhow::Result;

fn main() -> Result<std::process::ExitCode> {
    xpv::run_cli()
}
