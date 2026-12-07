//! Stdio JSON-RPC 2.0 MCP server for `xpv` exposing `look_inspect`, `look_compare`, and `book_rule`.

use std::io::{self, BufRead as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{Value, json};

use crate::catalog::Catalog;
use crate::cli::{LookArgs, OutputFormat, Theme};
use crate::compare::compare_pngs;
use crate::look::inspect;

/// Runs the line-delimited JSON-RPC 2.0 MCP server on stdin/stdout.
pub fn run_mcp() -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("parse error: {err}") }
                });
                writeln!(out, "{}", serde_json::to_string(&resp)?)?;
                out.flush()?;
                continue;
            }
        };

        let Some(id) = req.get("id").cloned() else {
            continue;
        };
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp = match handle_request(method, &params) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(err) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32603, "message": err.to_string() }
            }),
        };
        writeln!(out, "{}", serde_json::to_string(&resp)?)?;
        out.flush()?;
    }
    Ok(())
}

fn handle_request(method: &str, params: &Value) -> Result<Value> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "xpv",
                "version": env!("CARGO_PKG_VERSION"),
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(params),
        other => anyhow::bail!("unsupported MCP method '{other}'"),
    }
}

fn tool_definitions() -> Value {
    let readonly = json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
    });
    json!([
        {
            "name": "look_inspect",
            "description": "Inspect a chart, table, HTML page, Python/TypeScript file, URL, or PNG against 19 visualization books using headless Chrome DOM/SVG/pixel checks and AST rules.",
            "annotations": readonly,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "File path or http(s):// URL to inspect" },
                    "viewport": { "type": "string", "description": "WIDTHxHEIGHT viewport (default 1280x720)" },
                    "theme": { "type": "string", "enum": ["light", "dark"] },
                    "screenshot": { "type": "string", "description": "Optional output path for captured PNG" },
                    "compare": { "type": "string", "description": "Optional prior PNG path for pixel diff" },
                    "static_only": { "type": "boolean" },
                    "checklist": { "type": "boolean" }
                },
                "required": ["target"]
            }
        },
        {
            "name": "look_compare",
            "description": "Compare two PNG screenshots pixel-by-pixel and return changed pixel ratio and mean diff.",
            "annotations": readonly,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "before": { "type": "string", "description": "Path to baseline PNG" },
                    "after": { "type": "string", "description": "Path to updated PNG" }
                },
                "required": ["before", "after"]
            }
        },
        {
            "name": "book_rule",
            "description": "Look up a 19-book visualization or table rule by id or search query, with verbatim page citations.",
            "annotations": readonly,
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "Exact rule or finding id (e.g. zero-baseline)" },
                    "query": { "type": "string", "description": "Case-insensitive search substring when id is omitted" }
                }
            }
        }
    ])
}

fn handle_tool_call(params: &Value) -> Result<Value> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("tools/call missing tool name"))?;
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));

    let text = match name {
        "look_inspect" => {
            let target = args
                .get("target")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("look_inspect requires `target`"))?;
            let viewport = args
                .get("viewport")
                .and_then(Value::as_str)
                .unwrap_or("1280x720")
                .to_string();
            let theme = match args.get("theme").and_then(Value::as_str) {
                Some("dark") => Theme::Dark,
                _ => Theme::Light,
            };
            let look_args = LookArgs {
                target: target.to_string(),
                viewport,
                theme,
                screenshot: args
                    .get("screenshot")
                    .and_then(Value::as_str)
                    .map(PathBuf::from),
                compare: args
                    .get("compare")
                    .and_then(Value::as_str)
                    .map(PathBuf::from),
                session: None,
                checklist: args
                    .get("checklist")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                static_only: args
                    .get("static_only")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                format: OutputFormat::Json,
            };
            let report = inspect(&look_args)?;
            serde_json::to_string_pretty(&report)?
        }
        "look_compare" => {
            let before = args
                .get("before")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("look_compare requires `before`"))?;
            let after = args
                .get("after")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow::anyhow!("look_compare requires `after`"))?;
            let report = compare_pngs(Path::new(before), Path::new(after))?;
            serde_json::to_string_pretty(&report)?
        }
        "book_rule" => {
            let catalog = Catalog::load()?;
            if let Some(id) = args.get("id").and_then(Value::as_str) {
                let rule = catalog
                    .find_rule(id)
                    .ok_or_else(|| anyhow::anyhow!("unknown rule id '{id}'"))?;
                serde_json::to_string_pretty(rule)?
            } else {
                let query = args.get("query").and_then(Value::as_str);
                let rules = catalog.filter_rules(None, None, query);
                serde_json::to_string_pretty(&rules)?
            }
        }
        other => anyhow::bail!("unknown MCP tool '{other}'"),
    };

    Ok(json!({
        "content": [{ "type": "text", "text": text }]
    }))
}
