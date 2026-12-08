---
title: MCP Server
description: Expose xpv visual inspection tools over stdio JSON-RPC 2.0 MCP.
---

Run `xpv mcp` to expose three stdio JSON-RPC 2.0 tools:

| Tool | Purpose |
| --- | --- |
| `look_inspect` | Render a target and return screenshot path, DOM/SVG/WCAG/CVD metrics, and findings |
| `look_compare` | Render a target and compute a pixel diff against a baseline PNG |
| `book_rule` | Look up one canonical 19-book rule or list the full catalog |

## Client configuration (`mcp.json`)

```json
{
  "mcpServers": {
    "xpv": {
      "type": "stdio",
      "command": "uvx",
      "args": ["xpv@0.2.0", "mcp"]
    }
  }
}
```
