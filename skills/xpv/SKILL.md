---
name: xpv
description: >-
  Inspect, compare, and fix charts, tables, and visual dashboards with xpv's headless Chrome
  renderer, WCAG/CVD probe, Python/TypeScript AST checks, and 19-book catalog. Use when building
  or reviewing visualizations; don't use for static Python linting (xpd) or durable analysis
  workflows (xpo).
---

# Visual inspection with xpv

Render what the reader sees, inspect the captured PNG and metrics, and fix defects worst-first (`wrong`, then `bad`, then `ugly`).

## Commands

| Goal | Command |
| --- | --- |
| Render and inspect a target | `uvx xpv@latest look <target> --viewport 1280x720 --format json` |
| Compare against a baseline PNG | `uvx xpv@latest look <target> --compare <before.png> --format json` |
| Static AST checks without Chrome | `uvx xpv@latest look <target> --static-only --format json` |
| Look up a 19-book rule | `uvx xpv@latest book <id> --format json` |
| Generate a clean library starter | `uvx xpv@latest init --lang py\|ts --lib <lib>` |
| Start MCP 2026-07-28 server | `uvx xpv@latest mcp --root .` (or `--transport http`) |

## MCP Surfaces

`xpv mcp` exposes 6 structured tools (`look_inspect` with inline PNG image blocks & SEP-2663 `background: true` tasks, `look_compare`, `book_rule`, `starter_init`, `color_check`, `sidecar`), `xpv://` resources (`books`, `rules/{id}`, `conflicts`, `starters/{lang}/{lib}`), 4 guided prompts, and completions.

## Workflow

Check that the requested target exists and is supported. Rendering can run code and load remote assets. For untrusted inputs use local static checks or request a screenshot. Missing files, placeholders and static-only results cannot establish rendered quality.

1. For trusted, authorized renders choose unused paths. Run `uvx xpv@latest look <target> --screenshot <before.png> --format json` (or call MCP `look_inspect`).
2. Open the saved screenshot and review both visual readability and returned findings.
3. Report evidence by location, tier and source. Stop for review-only requests. For edits fix every `wrong` defect first, then `bad` and `ugly`.
4. Re-run at the same viewport with `--screenshot <after.png> --compare <before.png>` (or MCP `look_compare`) to verify visual improvement.
