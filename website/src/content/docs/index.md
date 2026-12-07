---
title: xpv
description: Stateless, visual-first 19-book chart, table, and view inspector for Python, TypeScript, and coding agents.
---

`xpv` renders HTML, Python, TypeScript, PNG, and live web targets through headless Chrome CDP, measures DOM, SVG, table, WCAG contrast, and color-vision-deficiency metrics, and checks data-visualization code against a 19-book defect catalog.

## Install

```sh
# Python / PyPI
uvx xpv commands --format json

# Node / npm
npx @dynd/xpv commands --format json
```

## Quick start

```sh
# Inspect a chart or dashboard with screenshot and JSON diagnostics
xpv look chart.py --viewport 1280x720 --theme light --format json

# Compare before and after renderings
xpv look after.html --compare before.png --format json

# Generate a clean starter for a supported library
xpv init --lang py --lib plotly
```

## Companion tools

- **`xpd`**: static Python linter and library index.
- **`xpo`**: durable Duroxide workflow orchestrator and cross-tool quest router.
