# Working in xpv

## Invariants

1. **Zero Duroxide, zero `llama-cpp-2`, zero unvendored C header dependencies.** `xpv` stays a single fast, stateless Rust binary cross-compilable with `maturin build --release --zig`.
2. **Keep `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` green** before every commit.
3. **Real CLI verification.** Prove changes against real HTML, Python, TypeScript, and PNG targets through `xpv look`, `xpv book`, `xpv init`, `xpv sidecar`, and `xpv mcp`.
4. **Canonical 19-book IDs.** Defect rule IDs map to `catalog/present.yml` so every finding cites a real book, page, and tier (`wrong` -> `bad` -> `ugly`).
