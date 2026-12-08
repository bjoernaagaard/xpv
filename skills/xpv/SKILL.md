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
| Render and inspect a target | `xpv look <target> --viewport 1280x720 --format json` |
| Compare against a baseline PNG | `xpv look <target> --compare <before.png> --format json` |
| Static AST checks without Chrome | `xpv look <target> --static-only --format json` |
| Look up a 19-book rule | `xpv book <id> --format json` |
| Generate a clean library starter | `xpv init --lang py\|ts --lib <lib>` |
| Start MCP 2026-07-28 server | `xpv mcp --root .` (or `--transport http`) |

## MCP Surfaces

`xpv mcp` exposes 5 structured tools (`look_inspect` with inline PNG image blocks & SEP-2663 `background: true` tasks, `look_compare`, `book_rule`, `starter_init`, `color_check`), `xpv://` resources (`books`, `rules/{id}`, `conflicts`, `starters/{lang}/{lib}`), SEP-2640 `skill://xpv/SKILL.md`, 4 guided prompts, and completions.

## Workflow

1. Run `xpv look <target> --format json` (or call MCP `look_inspect`).
2. Open the saved screenshot and review both visual readability and returned findings.
3. Fix every `wrong` defect first, then `bad` and `ugly`.
4. Re-run with `--compare <before.png>` (or MCP `look_compare`) to verify visual improvement.
