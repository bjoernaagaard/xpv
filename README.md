# xpv

Stateless, visual-first 19-book chart, table, and view inspector for Python, TypeScript, and coding agents.

## Commands

- `xpv look <target>`: Render `.html`, `.py`, `.ts`/`.tsx`/`.js`/`.jsx`, `.png`, or `http(s)://` URLs via headless Chrome CDP, write a PNG screenshot, measure real DOM/SVG/table/WCAG/CVD metrics, and run Python + TypeScript AST data-integrity checks. Supports `--viewport WxH`, `--theme light|dark`, `--screenshot`, `--compare <before.png>`, `--session <file.jsonl>`, `--checklist`, `--static-only`, and `--format json`.
- `xpv book [id]`: Browse or query the embedded 19-book catalog (`Tufte`, `Cleveland`, `Wilke`, `Knaflic`, `Few`, `Jenkinson`, `Munzner`, `Miller`, `Aigner`, `Wexler`, `Ware`, `Butterick`, `Brewer`, `Monmonier`, `Lanum`, `Slocum`).
- `xpv init --lang py|ts --lib <lib>`: Generate clean, zero-wrong-defect starters for `recharts`, `observable-plot`, `echarts`, `tanstack-table`, `ag-grid`, `plotly`, `altair`, and `great-tables`.
- `xpv commands --format json`: Machine-readable CLI manifest for coding agents.
- `xpv sidecar --out <path>`: Export a `schema_version: 2` sidecar index JSON auto-discovered by `xpd find` under `$XDG_DATA_HOME/xpd/indexes.d/`.
- `xpv mcp`: Stdio JSON-RPC 2.0 MCP server exposing `look_inspect`, `look_compare`, and `book_rule`.

## Distribution

- Python / PyPI: `maturin` binary wheel (`pyproject.toml`, `uvx xpv`).
- Node / npm: `@dynd/xpv` wrapper (`npm/package.json`, `npx @dynd/xpv`).
