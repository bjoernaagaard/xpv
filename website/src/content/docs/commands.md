---
title: Commands
description: CLI reference for xpv subcommands and flags.
---

## `xpv look <target>`

Render `.html`, `.py`, `.ts`, `.tsx`, `.js`, `.jsx`, `.png`, or `http(s)://` URLs via headless Chrome CDP, write a PNG screenshot, measure DOM/SVG/table/WCAG/CVD metrics, and run Python and TypeScript AST data-integrity checks.

Key flags:
- `--viewport WxH`: viewport dimensions for rendering.
- `--theme light|dark`: preferred color scheme.
- `--screenshot <path>`: output path for the captured PNG.
- `--compare <before.png>`: pixel diff against a baseline capture.
- `--session <file.jsonl>`: append structured inspection events.
- `--checklist`: include book checklist items.
- `--static-only`: run AST checks without launching Chrome.
- `--format json`: machine-readable output.

## `xpv book [id]`

Browse or query the embedded 19-book catalog (`Tufte`, `Cleveland`, `Wilke`, `Knaflic`, `Few`, `Jenkinson`, `Munzner`, `Miller`, `Aigner`, `Wexler`, `Ware`, `Butterick`, `Brewer`, `Monmonier`, `Lanum`, `Slocum`).

## `xpv init --lang py|ts --lib <lib>`

Generate clean, zero-wrong-defect starters for `recharts`, `observable-plot`, `echarts`, `tanstack-table`, `ag-grid`, `plotly`, `altair`, and `great-tables`.

## `xpv sidecar --out <path>`

Export a `schema_version: 2` sidecar index JSON auto-discovered by `xpd find` under `$XDG_DATA_HOME/xpd/indexes.d/`.

## `xpv commands --format json`

Emit the machine-readable command manifest for coding agents.

## `xpv mcp`

Start the stdio JSON-RPC 2.0 MCP server.
