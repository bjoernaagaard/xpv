//! Entrypoint for the `xpv` visual-first presentation inspector.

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
