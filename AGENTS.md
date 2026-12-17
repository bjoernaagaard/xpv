# Working in xpv

Use `uvx xpd@latest`, `uvx xpo@latest` and `uvx xpv@latest` for published tools, including companion calls and MCP. To verify unreleased changes, use the checkout binary or staged wheel explicitly. Build the docs against the checkout with `npm ci --prefix website && npm run build --prefix website`.

Fast check: `hk check --all`. Full gate: `hk check --all --profile ci`. The hk `pre-push` hook runs every step regardless of profile, so `git push` runs the full gate. There is no forge CI and there are no self-hosted runners. The `ci_contract` step (`ci-contract.pkl`) fails any workflow job that targets one.

Release profile: `hk check --all --profile release` builds `dist/` and smoke-tests the native wheel (see RELEASING.md). `.github/workflows/{ci,release}.yml` only delegate to `hk` (public mirror, hosted runners).

Release by hand with [RELEASING.md](RELEASING.md): Linux wheels on `vps`, the macOS wheel on `mini`. Production docs follow PyPI publication. If promotion fails, rerun its step at the published revision, verify the public pages, then tag. Never republish a version.

## Invariants

Prior Art: headless Chromium, `maturin`, `clippy` and `hk` builtins. Mark any Bespoke script per ADR 0008 in `dynd/fleet`.

1. **Zero Duroxide, zero `llama-cpp-2`, zero unvendored C header dependencies.** `xpv` stays a single fast, stateless Rust binary cross-compilable with `maturin build --release --zig`.
2. **Keep `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` green** before every commit.
3. **Real CLI verification.** Prove changes against real HTML, Python, TypeScript, and PNG targets through `xpv look`, `xpv rules`, `xpv init`, `xpv sidecar`, and `xpv mcp`.
4. **Original MIT-clean ruleset.** Every mechanical finding maps 1:1 to `catalog/rules.yml` (`schema_version: 2`, `error` -> `warning` -> `style`, `dashboard|publication|table` profiles) backed only by open standards and math; `build.rs` rejects unknown legacy fields, 64-hex digests, and `p.<digits>` page citations at compile time.
