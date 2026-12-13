//! `kit mcp`: the commands as tools for an agent, over the Model Context Protocol (JSON-RPC,
//! one message per line on stdin and stdout).
//!
//! Register it with an agent that runs in your project's folder, for example:
//! `claude mcp add kit -- kit mcp`. Each call reloads the projects, so the agent sees what
//! you change in the app, and the app picks up what the agent changes.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};

use crate::cli::{self, Changes, Ctx, NewItem};
use crate::model::{Kind, Status, now};
use crate::remind;
use crate::store::Store;

const INSTRUCTIONS: &str = "\
KeepInTrack (kit) is the user's to-do tree for this project: bugs, features, tasks, chores \
and notes, each with notes and sub-items, and a status of todo, doing or done. Items have \
stable ids (#12). Use next_item to find what to work on, set an item to doing when you start \
it and done when it is finished, add sub-items for the steps of bigger work, and add a note \
with what you found or changed. Set remind_at on an item when the user asks to be reminded \
about it. Ask before deleting items you did not create.";

fn project_prop() -> Value {
    json!({
        "type": "string",
        "description": "The project's name or id. Leave it out for the project of the folder kit runs in."
    })
}

fn tools() -> Value {
    let id = json!({ "type": "integer", "description": "The item's id (the #number)." });
    let kind = json!({ "type": "string", "enum": ["bug", "feature", "task", "chore", "note"] });
    let status = json!({ "type": "string", "enum": ["todo", "doing", "done"] });
    json!([
        {
            "name": "list_projects",
            "description": "Every tracked project, with its folder and how many items are todo, doing and done.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_items",
            "description": "The project's items in tree order, with ids, depth, kind, status, title and notes.",
            "inputSchema": { "type": "object", "properties": {
                "project": project_prop(),
                "open_only": { "type": "boolean", "description": "Leave out done items with nothing open under them." }
            } }
        },
        {
            "name": "show_item",
            "description": "One item with its notes, its ancestors and its sub-items.",
            "inputSchema": { "type": "object", "properties": { "id": id, "project": project_prop() }, "required": ["id"] }
        },
        {
            "name": "next_item",
            "description": "What to work on next: an item in progress, else a pinned one, else the first open one; leaves first. Null when nothing is open.",
            "inputSchema": { "type": "object", "properties": { "project": project_prop() } }
        },
        {
            "name": "add_item",
            "description": "Adds an item, last at the top level or under a parent. Returns it, with its id.",
            "inputSchema": { "type": "object", "properties": {
                "kind": kind, "title": { "type": "string" },
                "parent": { "type": "integer", "description": "Put it under this item." },
                "notes": { "type": "string" },
                "project": project_prop()
            }, "required": ["kind", "title"] }
        },
        {
            "name": "update_item",
            "description": "Changes an item: any of status, title, notes (replaces them), kind, pinned, parent (an id, or 0 for the top level), and remind_at (when the user gets a desktop notification about it).",
            "inputSchema": { "type": "object", "properties": {
                "id": id, "status": status, "title": { "type": "string" },
                "notes": { "type": "string" }, "kind": kind, "pinned": { "type": "boolean" },
                "parent": { "type": "integer" },
                "remind_at": { "type": "string", "description": "When to notify the user: 'in 2h', 'tomorrow 9:00', 'fri 14:00', '2026-12-20 14:00', or an RFC 3339 time. An empty string removes the reminder." },
                "project": project_prop()
            }, "required": ["id"] }
        },
        {
            "name": "add_note",
            "description": "Adds a line to an item's notes, keeping what is there.",
            "inputSchema": { "type": "object", "properties": {
                "id": id, "text": { "type": "string" }, "project": project_prop()
            }, "required": ["id", "text"] }
        },
        {
            "name": "delete_item",
            "description": "Deletes an item and all its sub-items. The user can undo it in the app only while it is open, so ask first.",
            "inputSchema": { "type": "object", "properties": { "id": id, "project": project_prop() }, "required": ["id"] }
        },
        {
            "name": "export_markdown",
            "description": "The project as a Markdown checklist, for a PR description or a summary.",
            "inputSchema": { "type": "object", "properties": { "project": project_prop() } }
        }
    ])
}

fn id_arg(args: &Value, key: &str) -> Result<u64> {
    args.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| anyhow!("'{key}' must be an item id (a whole number)"))
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn kind_arg(args: &Value) -> Result<Option<Kind>> {
    str_arg(args, "kind")
        .map(|k| Kind::parse(k).ok_or_else(|| anyhow!("'{k}' is not a kind")))
        .transpose()
}

/// Runs one tool and gives its result as JSON.
fn call(store: Store, cwd: PathBuf, name: &str, args: &Value) -> Result<Value> {
    let mut ctx = Ctx::open(store, cwd)?;
    let sel = str_arg(args, "project").map(String::from);
    let sel = sel.as_deref();
    Ok(match name {
        "list_projects" => ctx.projects.iter().map(cli::project_json).collect(),
        "list_items" => {
            let open = args
                .get("open_only")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            cli::list_json(ctx.project(sel)?, open)
        }
        "show_item" => {
            let p = ctx.project(sel)?;
            cli::show_json(p, cli::get(p, id_arg(args, "id")?)?)
        }
        "next_item" => {
            let p = ctx.project(sel)?;
            p.next_item().map_or(Value::Null, |i| cli::show_json(p, i))
        }
        "add_item" => {
            let new = NewItem {
                kind: kind_arg(args)?.ok_or_else(|| anyhow!("'kind' is needed"))?,
                title: str_arg(args, "title").unwrap_or_default().to_string(),
                under: args.get("parent").and_then(Value::as_u64),
                notes: str_arg(args, "notes").map(String::from),
            };
            let id = cli::add(&mut ctx, sel, &new)?;
            let p = ctx.project(sel)?;
            cli::item_json(p, cli::get(p, id)?)
        }
        "update_item" => {
            let id = id_arg(args, "id")?;
            let status = str_arg(args, "status")
                .map(|s| Status::parse(s).ok_or_else(|| anyhow!("'{s}' is not a status")))
                .transpose()?;
            let changes = Changes {
                title: str_arg(args, "title").map(String::from),
                notes: str_arg(args, "notes").map(String::from),
                kind: kind_arg(args)?,
                status,
                pinned: args.get("pinned").and_then(Value::as_bool),
                under: args
                    .get("parent")
                    .and_then(Value::as_u64)
                    .map(|p| (p != 0).then_some(p)),
                remind: str_arg(args, "remind_at")
                    .map(|s| match s.trim() {
                        "" => Ok(None),
                        s => remind::parse_when(s, now())
                            .map(Some)
                            .map_err(|e| anyhow!(e)),
                    })
                    .transpose()?,
            };
            cli::edit(&mut ctx, sel, id, &changes)?;
            let p = ctx.project(sel)?;
            let mut v = cli::show_json(p, cli::get(p, id)?);
            if let Some(par) = cli::get(p, id)?.parent
                && p.ready_to_close(par)
            {
                v["note"] = json!(format!(
                    "Everything under #{par} is done now; it can probably be closed too."
                ));
            }
            v
        }
        "add_note" => {
            let id = id_arg(args, "id")?;
            cli::note(&mut ctx, sel, id, str_arg(args, "text").unwrap_or_default())?;
            let p = ctx.project(sel)?;
            cli::item_json(p, cli::get(p, id)?)
        }
        "delete_item" => {
            let n = cli::remove(&mut ctx, sel, id_arg(args, "id")?)?;
            json!({ "deleted": n })
        }
        "export_markdown" => Value::String(ctx.project(sel)?.to_markdown()),
        _ => return Err(anyhow!("no tool called '{name}'")),
    })
}

/// The reply to one message, or `None` for a notification.
fn handle(data_dir: &std::path::Path, cwd: &std::path::Path, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params
                .get("protocolVersion")
                .cloned()
                .unwrap_or(json!("2025-06-18")),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "kit", "version": env!("CARGO_PKG_VERSION") },
            "instructions": INSTRUCTIONS,
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let out = Store::at(data_dir.to_path_buf())
                .and_then(|store| call(store, cwd.to_path_buf(), name, &args));
            match out {
                Ok(v) => {
                    let text = match v {
                        Value::String(s) => s,
                        v => serde_json::to_string_pretty(&v).unwrap_or_default(),
                    };
                    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
                }
                Err(e) => json!({
                    "content": [{ "type": "text", "text": format!("{e:#}") }],
                    "isError": true
                }),
            }
        }
        _ => {
            return Some(json!({
                "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": format!("unknown method '{method}'") }
            }));
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Answers messages on stdin until it closes.
pub fn serve(store: Store, cwd: PathBuf) -> Result<()> {
    let data_dir = store.dir().to_path_buf();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&data_dir, &cwd, &msg),
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": format!("not JSON: {e}") }
            })),
        };
        if let Some(r) = reply {
            writeln!(stdout, "{r}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_mcp() {
        let root = std::env::temp_dir().join(format!("kit-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("app");
        std::fs::create_dir_all(&folder).unwrap();
        let data = root.join("data");
        let mut ctx = Ctx::open(Store::at(data.clone()).unwrap(), folder.clone()).unwrap();
        ctx.init(None, folder.clone()).unwrap();

        let send = |m: Value| handle(&data, &folder, &m);
        let init = send(json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}))
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "kit");
        assert!(send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let tools = send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 9);

        let call = |id: u64, name: &str, args: Value| {
            let r = send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
                "params":{"name":name,"arguments":args}}))
            .unwrap();
            let text = r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .to_string();
            (r["result"]["isError"].as_bool().unwrap(), text)
        };
        let (err, text) = call(3, "add_item", json!({"kind":"bug","title":"Crash"}));
        assert!(!err, "{text}");
        let added: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(added["id"], 1);
        let (err, _) = call(4, "update_item", json!({"id":1,"status":"doing"}));
        assert!(!err);
        let (err, text) = call(8, "update_item", json!({"id":1,"remind_at":"in 2h"}));
        assert!(!err, "{text}");
        let item: Value = serde_json::from_str(&text).unwrap();
        assert!(item["remind_at"].is_string());
        let (err, text) = call(9, "update_item", json!({"id":1,"remind_at":"someday"}));
        assert!(err && text.contains("Could not read"), "{text}");
        let (_, text) = call(5, "next_item", json!({}));
        let next: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(next["status"], "doing");
        let (err, text) = call(6, "show_item", json!({"id":42}));
        assert!(err && text.contains("no item #42"), "{text}");
        let bad = send(json!({"jsonrpc":"2.0","id":7,"method":"nope"})).unwrap();
        assert_eq!(bad["error"]["code"], -32601);
        std::fs::remove_dir_all(root).unwrap();
    }
}
