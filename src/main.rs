//! Entrypoint for the `xpv` visual-first presentation inspector.

use anyhow::Result;

fn main() -> Result<()> {
    xpv::run_cli()
}
