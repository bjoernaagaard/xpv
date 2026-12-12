# xpv

Stateless, visual-first 19-book chart, table, and view inspector for Python, TypeScript, and coding agents.

## Commands

- `xpv look <target>`: Render `.html`, `.py`, `.ts`/`.tsx`/`.js`/`.jsx`, `.png`, or `http(s)://` URLs via headless Chrome CDP, write a PNG screenshot, measure real DOM/SVG/table/WCAG/CVD metrics, and run Python + TypeScript AST data-integrity checks. Supports `--viewport WxH`, `--theme light|dark`, `--screenshot`, `--compare <before.png>`, `--session <file.jsonl>`, `--checklist`, `--static-only`, and `--format json`.
- `xpv book [id]`: Browse or query the embedded 19-book catalog (`Tufte`, `Cleveland`, `Wilke`, `Knaflic`, `Few`, `Jenkinson`, `Munzner`, `Miller`, `Aigner`, `Wexler`, `Ware`, `Butterick`, `Brewer`, `Monmonier`, `Lanum`, `Slocum`).
- `xpv init --lang py|ts --lib <lib>`: Generate clean, zero-wrong-defect starters for `recharts`, `observable-plot`, `echarts`, `uplot`, `plotly`, `tanstack-table`, `ag-grid`, `altair`, and `great-tables`.
- `xpv commands --format json`: Machine-readable CLI manifest for coding agents.
- `xpv sidecar --out <path>`: Export a `schema_version: 2` sidecar index JSON auto-discovered by `xpd find` under `$XDG_DATA_HOME/xpd/indexes.d/` (the MCP `sidecar` tool writes `.xpd/indexes/xpv.json` in the project root by default).
- `xpv mcp [--root DIR] [--transport stdio|http] [--host 127.0.0.1] [--port 8000]`: Official Rust `rmcp` MCP `2026-07-28` server (6 structured tools with inline PNG images: `look_inspect`, `look_compare`, `book_rule`, `starter_init`, `color_check`, `sidecar`; self-contained instructions; `xpv://` resources & templates; 4 prompts; completions; SEP-2663 tasks; MRTR roots; opt-in Streamable HTTP with `XPV_MCP_AUTH_TOKEN`).

## Distribution

Use the PyPI package for Python, JavaScript, and TypeScript projects. Run `uvx xpv look chart.tsx` once or install the CLI with `uv tool install xpv`.

The npm wrapper `@dynd/xpv` and its platform packages are **legacy**. Use `uvx xpv` with the same arguments. Both distributions launch the Rust CLI.
