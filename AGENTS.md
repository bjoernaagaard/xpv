# xpv

Use the checkout binary for changes. The installed CLI and MCP server use the fleet pin.
Derive findings from public standards and mathematics so the catalog remains original and MIT compatible.
Keep dependencies self contained because Zig wheel builds lack target system headers.

Before committing, run `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`.
Run `cargo deny --locked check bans` and `cargo test --locked --test smoke`.
The smoke tests exercise the real CLI, MCP server and Chromium renderer.

After CLI JSON, MCP schema or argument changes, sidecar changes or a release, run
`cargo xtask run contract` in `../xpo`. This checks the published interfaces.

Follow [the release procedure](RELEASING.md). Tag only after production docs match the PyPI commit.
If promotion fails, repeat only the docs step because PyPI versions cannot be replaced.
