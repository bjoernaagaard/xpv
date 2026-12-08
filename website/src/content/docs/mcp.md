---
title: MCP Server
description: Expose xpv visual inspection, inline PNG capture, 19-book catalog, starters, color science, and skills over MCP 2026-07-28.
---

Run `xpv mcp` (stdio default, or `--transport http --host 127.0.0.1 --port 8000` with `XPV_MCP_AUTH_TOKEN` off loopback) to serve the official Rust `rmcp` MCP `2026-07-28` server (with backward-compatible `2025-11-25`..`2024-11-05` handshakes).

## Tools (JSON Schema 2020-12 `outputSchema` + `structuredContent`)

| Tool | Purpose |
| --- | --- |
| `look_inspect` | Render a chart/table/URL/file via headless Chrome + AST rules, returning structured defects, an inline PNG image block (`include_image: true`), and optional SEP-2663 `background: true` tasks |
| `look_compare` | Compare two PNG screenshots pixel-by-pixel with optional inline before/after PNG image blocks |
| `book_rule` | Look up one canonical 19-book rule, finding id, or book key, or filter rules by `tier`, `workflow`, and `query` |
| `starter_init` | List, inspect, or write clean 19-book Python and TypeScript visualization starters |
| `color_check` | Check palettes for WCAG 2.1 contrast, OKLCH saturation, OKLab distance, and Machado (2009) CVD collisions |

## Resources, Skills, Prompts & Completions

- **Resources & templates:** `xpv://version`, `xpv://books`, `xpv://books/{book}`, `xpv://rules`, `xpv://rules/{id}`, `xpv://conflicts`, `xpv://starters`, `xpv://starters/{lang}/{lib}`
- **SEP-2640 Skills:** `skill://xpv/SKILL.md` (`skills/list`, `skills/get`, `resources/read`)
- **Prompts & completions:** `inspect_visual`, `fix_visual_defects`, `scaffold_chart`, `audit_palette` with argument completion for `book`, `id`, `tier`, `workflow`, `lang`, and `lib`
- **Root sandboxing:** `--root <dir>`, `XPV_MCP_ROOT`, or `XPV_MCP_USE_CLIENT_ROOTS=1` (MRTR / `roots/list`); local paths stay inside root while `http(s)://` URLs remain allowed for `look_inspect`

## Client configuration (`mcp.json`)

```json
{
  "mcpServers": {
    "xpv": {
      "type": "stdio",
      "command": "uvx",
      "args": ["xpv@0.3.0", "mcp"]
    }
  }
}
```
