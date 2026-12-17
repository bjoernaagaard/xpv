# xpv

Stateless, visual-first chart, table, and dashboard inspector for Python, TypeScript, and coding agents.

## Commands

- `uvx xpv@latest look <target>`: Render `.html`, `.py`, `.ts`/`.tsx`/`.js`/`.jsx`/`.mjs`/`.cjs`/`.mts`/`.cts`, `.png`, or `http(s)://` URLs via headless Chrome CDP, write a PNG screenshot, measure real DOM/SVG/table/WCAG/CVD metrics, and run Python + TypeScript AST data-integrity checks (including ECharts `setOption`). Supports `--viewport WxH`, `--theme light|dark`, `--profile auto|dashboard|publication|table`, `--screenshot`, `--compare <before.png>`, `--session <file.jsonl>`, `--checklist`, `--static-only`, `--format json`, and `--fail-on error|warning|style` (exit 1 on defects at or above the severity, or when no rule applied to the inspected surface).
- `uvx xpv@latest rules [id]`: Browse or query the embedded original MIT-clean v2 ruleset (84 rules: 66 compiled mechanical findings + 18 profile-scoped review checklist rules across 6 groups and `dashboard`, `publication`, and `table` profiles). Supports `--severity`, `--profile`, `--group`, `--mode`, `--search`, and `--format json`.
- `uvx xpv@latest init --lang py|ts --lib <lib> [--out <file>]` (or `--list`): List or generate clean, zero-defect starters for `recharts`, `observable-plot`, `echarts`, `uplot`, `plotly`, `tanstack-table`, `ag-grid`, `altair`, and `great-tables`.
- `uvx xpv@latest commands --format json`: Machine-readable CLI manifest for coding agents.
- `uvx xpv@latest sidecar --out <path>`: Export a `schema_version: 2` sidecar index JSON auto-discovered by `xpd find` under `$XDG_DATA_HOME/xpd/indexes.d/` (the MCP `sidecar` tool writes `.xpd/indexes/xpv.json` in the project root by default).
- `uvx xpv@latest mcp [--root DIR] [--transport stdio|http] [--host 127.0.0.1] [--port 8000]`: Official Rust `rmcp` MCP `2026-07-28` server (6 structured tools with inline PNG images: `look_inspect`, `look_compare`, `rule_lookup`, `starter_init`, `color_check`, `sidecar`; self-contained instructions; `xpv://version`, `xpv://rules`, `xpv://rules/{id}`, `xpv://starters`, `xpv://starters/{lang}/{lib}`; 4 prompts; completions; SEP-2663 tasks; MRTR roots; opt-in Streamable HTTP with Bearer auth and Host/Origin validation).

## Environment variables

- `XPV_CHROME`: Explicit path to Chrome or Chromium binary for CDP rendering.
- `XPV_MCP_ROOT`: Default sandbox root for `uvx xpv@latest mcp` when `--root` is omitted.
- `XPV_MCP_USE_CLIENT_ROOTS`: Set to `1` on stdio MCP to query client roots via MRTR or `roots/list`.
- `XPV_MCP_AUTH_TOKEN`: Required Bearer token for `uvx xpv@latest mcp --transport http` on non-loopback hosts or with non-loopback `XPV_MCP_ALLOWED_HOSTS`.
- `XPV_MCP_ALLOWED_HOSTS`: Comma-separated extra `Host` header allow-list for `--transport http` DNS-rebinding checks.
- `XPV_MCP_ALLOWED_ORIGINS`: Comma-separated extra `Origin` header allow-list for `--transport http` browser/CORS checks.

## Distribution

Use the PyPI package for Python, JavaScript, and TypeScript projects. Run `uvx xpv@latest look chart.tsx` to use the latest release.

The npm wrapper `@dynd/xpv` is retired and receives no further releases. Replace it with `uvx xpv@latest` and keep your existing arguments.

## Development and documentation

Run published tools with `uvx xpd@latest`, `uvx xpo@latest` and `uvx xpv@latest`. Use a checkout binary only to test unreleased changes.

`npm ci --prefix website && npm run build --prefix website` builds the CLI from this checkout and verifies the exported site against Cargo. Run `node website/scripts/check-version.mjs --live` after installing the website dependencies to compare the public pages with the latest release. Run `hk check --all` for the full CI gate including this docs build, or `hk check --all --profile '!ci'` for fast checks. The hk pre-push hook uses the CI profile and adds an audit of changed Python scripts. Production documentation follows successful package publication. [RELEASING.md](RELEASING.md) covers the manual release.
