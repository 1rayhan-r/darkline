//! `mcp`: every command as a Model Context Protocol tool, over JSON-RPC 2.0 on stdio (one
//! message per line). Tools and their input schemas come from the same clap definitions the
//! command line parses, so the two never drift; a call runs the command in-process with
//! `--json` and returns what it printed.

use crate::out::{Fail, base64};
use crate::{Cli, Global, run_captured};
use clap::{Args, CommandFactory};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::sync::Mutex;

#[derive(Args, Debug)]
pub struct McpArgs {}

const SKIP: &[&str] = &["batch", "mcp", "help"];
const SKIP_ARGS: &[&str] = &["help", "version", "json", "quiet"];

fn tool_list() -> Vec<Value> {
    let mut root = Cli::command();
    root.build();
    root.get_subcommands()
        .filter(|c| !SKIP.contains(&c.get_name()))
        .map(|c| {
            let meta = crate::meta::meta(c.get_name());
            let mut props = serde_json::Map::new();
            let mut required = Vec::new();
            for a in c.get_arguments().filter(|a| !SKIP_ARGS.contains(&a.get_id().as_str()) && !a.is_hide_set()) {
                let id = a.get_id().to_string();
                let help = a.get_help().map(|h| h.to_string()).unwrap_or_default();
                let takes = a.get_action().takes_values();
                let multiple = matches!(a.get_action(), clap::ArgAction::Append) || a.get_num_args().is_some_and(|n| n.max_values() > 1) || a.get_value_delimiter().is_some();
                let choices: Vec<String> = a.get_possible_values().iter().filter(|v| !v.is_hide_set()).map(|v| v.get_name().to_string()).collect();
                let mut item = if !choices.is_empty() { json!({"type": "string", "enum": choices}) } else { json!({"type": "string"}) };
                let schema = if !takes {
                    json!({"type": "boolean", "description": help})
                } else if multiple {
                    json!({"type": "array", "items": item, "description": help})
                } else {
                    if let Some(d) = a.get_default_values().first() {
                        item["default"] = json!(d.to_string_lossy());
                    }
                    item["description"] = json!(help);
                    item
                };
                if a.is_required_set() {
                    required.push(id.clone());
                }
                props.insert(id, schema);
            }
            let about = c.get_about().map(|s| s.to_string()).unwrap_or_default();
            let outputs = meta.map(|m| m.outputs.iter().map(|o| crate::out::schema(o)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            let mut desc = about;
            if !outputs.is_empty() {
                desc.push_str(&format!(" Returns {outputs} JSON (`{} schema {}` has the JSON Schema).", crate::out::BIN, c.get_name()));
            }
            if meta.is_some_and(|m| m.experimental) {
                desc.push_str(" Experimental.");
            }
            json!({
                "name": c.get_name(),
                "description": desc,
                "inputSchema": {"type": "object", "properties": props, "required": required},
                "annotations": {"readOnlyHint": !meta.is_some_and(|m| m.writes), "destructiveHint": false, "idempotentHint": true},
            })
        })
        .collect()
}

/// Tool arguments as a command line, in the order clap declares them.
fn argv(name: &str, args: &serde_json::Map<String, Value>) -> Result<Vec<String>, String> {
    let mut root = Cli::command();
    root.build();
    let cmd = root.find_subcommand(name).filter(|_| !SKIP.contains(&name)).ok_or_else(|| format!("no tool called `{name}`"))?;
    let mut out = vec![name.to_string()];
    let mut flags = Vec::new();
    let known: Vec<String> = cmd.get_arguments().map(|a| a.get_id().to_string()).collect();
    for k in args.keys() {
        if !known.contains(k) {
            return Err(format!("`{name}` has no argument `{k}`"));
        }
    }
    let as_str = |v: &Value| -> String {
        match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    };
    for a in cmd.get_arguments() {
        let id = a.get_id().as_str();
        let Some(v) = args.get(id) else { continue };
        if a.is_positional() {
            match v {
                Value::Array(items) => out.extend(items.iter().map(as_str)),
                other => out.push(as_str(other)),
            }
            continue;
        }
        let long = format!("--{}", a.get_long().unwrap_or(id));
        if !a.get_action().takes_values() {
            if v.as_bool().unwrap_or(false) {
                flags.push(long);
            }
            continue;
        }
        match v {
            Value::Array(items) => {
                for i in items {
                    flags.push(long.clone());
                    flags.push(as_str(i));
                }
            }
            Value::Null => {}
            other => {
                flags.push(long);
                flags.push(as_str(other));
            }
        }
    }
    // Positionals first, then `--` is unnecessary since flags follow.
    out.extend(flags);
    out.push("--json".into());
    Ok(out)
}

fn call(name: &str, args: &serde_json::Map<String, Value>) -> Value {
    let argv = match argv(name, args) {
        Ok(a) => a,
        Err(m) => return json!({"content": [{"type": "text", "text": Fail::usage(m).json().to_string()}], "isError": true}),
    };
    let (code, cap) = run_captured(&argv, &Global::default());
    let mut content = Vec::new();
    let mut structured = None;
    let png = cap.stdout.starts_with(b"\x89PNG");
    let jpeg = cap.stdout.starts_with(&[0xFF, 0xD8, 0xFF]);
    if png || jpeg {
        content.push(json!({"type": "image", "mimeType": if png { "image/png" } else { "image/jpeg" }, "data": base64(&cap.stdout)}));
    } else {
        match String::from_utf8(cap.stdout) {
            Ok(s) => {
                let lines: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
                if lines.len() == 1
                    && let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(lines[0])
                {
                    structured = Some(v);
                }
                if !s.is_empty() {
                    content.push(json!({"type": "text", "text": s}));
                }
            }
            Err(e) => content.push(json!({"type": "text", "text": format!("(binary output, base64) {}", base64(e.as_bytes()))})),
        }
    }
    let err = String::from_utf8_lossy(&cap.stderr).into_owned();
    if !err.trim().is_empty() {
        content.push(json!({"type": "text", "text": err}));
    }
    if content.is_empty() {
        content.push(json!({"type": "text", "text": ""}));
    }
    let mut r = json!({"content": content, "isError": code != 0 && code != 1});
    if let Some(s) = structured {
        r["structuredContent"] = s;
    }
    r
}

pub fn run(_: &McpArgs, _g: &Global) -> Result<(), Fail> {
    crate::input::enable_cache();
    let out = Mutex::new(std::io::stdout());
    let send = |v: Value| {
        let mut o = out.lock().unwrap();
        let _ = writeln!(o, "{v}");
        let _ = o.flush();
    };
    std::thread::scope(|s| {
        for l in std::io::stdin().lock().lines() {
            let Ok(l) = l else { break };
            if l.trim().is_empty() {
                continue;
            }
            let msg: Value = match serde_json::from_str(&l) {
                Ok(v) => v,
                Err(e) => {
                    send(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": format!("parse error: {e}")}}));
                    continue;
                }
            };
            let id = msg.get("id").cloned();
            let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
            let params = msg.get("params").cloned().unwrap_or(json!({}));
            let Some(id) = id else { continue }; // a notification
            let reply = |result: Result<Value, (i64, String)>| match result {
                Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
                Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
            };
            match method.as_str() {
                "initialize" => {
                    let version = params.get("protocolVersion").and_then(|v| v.as_str()).unwrap_or("2025-06-18").to_string();
                    send(reply(Ok(json!({
                        "protocolVersion": version,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": Cli::command().get_name(), "version": env!("CARGO_PKG_VERSION")},
                        "instructions": "PDF tools: inspect, extract text, search, render, OCR, and write new PDFs. Page numbers are 1-based; coordinates are points from the top-left of the displayed page. Writing tools never overwrite inputs unless in_place is set; dry_run reports without writing.",
                    }))));
                }
                "ping" => send(reply(Ok(json!({})))),
                "tools/list" => send(reply(Ok(json!({"tools": tool_list()})))),
                "tools/call" => {
                    let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
                    let args = params.get("arguments").and_then(|a| a.as_object()).cloned().unwrap_or_default();
                    let send = &send;
                    s.spawn(move || {
                        let r = call(&name, &args);
                        send(json!({"jsonrpc": "2.0", "id": id, "result": r}));
                    });
                }
                "resources/list" => send(reply(Ok(json!({"resources": []})))),
                "prompts/list" => send(reply(Ok(json!({"prompts": []})))),
                other => send(reply(Err((-32601, format!("method not found: {other}"))))),
            }
        }
    });
    Ok(())
}
