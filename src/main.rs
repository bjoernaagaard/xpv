//! Entrypoint for the `xpv` visual-first presentation inspector.

#[allow(clippy::print_stderr, reason = "CLI errors go to stderr")]
fn main() -> std::process::ExitCode {
    match xpv::run_cli() {
        Ok(code) => code,
        Err(err) => {
            let safe = format!("{err:#}")
                .replace(|ch: char| ch.is_control() && ch != '\n' && ch != '\t', "");
            eprintln!("Error: {safe}");
            std::process::ExitCode::FAILURE
        }
    }
}
