//! Module that contains MCP settings edits for agents that use TOML.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::error::{Result, err};
use toml::Value as Toml;

pub(super) fn merge_codex_config_toml(
    src_map: &serde_json::Map<String, serde_json::Value>,
    target_path: &Path,
    overwrite: bool,
) -> Result<()> {
    let mut root = load_or_empty_toml(target_path, "Codex")?;
    let mcp_tbl = mcp_servers_mut(&mut root, "Codex")?;

    for (name, cfg) in src_map {
        if !overwrite && mcp_tbl.contains_key(name) {
            continue;
        }
        let table = json_mcp_server_to_codex_toml_table(cfg)?;
        mcp_tbl.insert(name.clone(), Toml::Table(table));
    }

    write_toml(target_path, &root, "Codex config.toml")
}

pub(super) fn remove_server(server_name: &str, target_path: &Path) -> Result<()> {
    let mut root = load_or_empty_toml(target_path, "Codex")?;
    if let Some(mcp) = root
        .as_table_mut()
        .and_then(|t| t.get_mut("mcp_servers"))
        .and_then(|m| m.as_table_mut())
    {
        mcp.remove(server_name);
    }
    write_toml(target_path, &root, "Codex config.toml")
}

/// Every server name under `[mcp_servers]`. Read-only; empty when the file is
/// absent or unparseable.
pub(super) fn list_server_names(target_path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(target_path) else {
        return Vec::new();
    };
    let Ok(val) = toml::from_str::<Toml>(&text) else {
        return Vec::new();
    };
    val.get("mcp_servers")
        .and_then(|v| v.as_table())
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default()
}

/// One `[mcp_servers.<name>]` table converted to JSON. Read-only; `None` when
/// the file or the server is absent.
pub(super) fn read_server(server_name: &str, target_path: &Path) -> Option<serde_json::Value> {
    let val: Toml = toml::from_str(&fs::read_to_string(target_path).ok()?).ok()?;
    let server = val.get("mcp_servers")?.get(server_name)?;
    serde_json::to_value(server).ok()
}

pub(super) fn servers_present(server_names: &[String], target_path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(target_path) else {
        return false;
    };
    let Ok(val) = toml::from_str::<Toml>(&text) else {
        return false;
    };
    let Some(map) = val.get("mcp_servers").and_then(|v| v.as_table()) else {
        return false;
    };
    server_names.iter().all(|name| map.contains_key(name))
}

fn load_or_empty_toml(target_path: &Path, agent: &str) -> Result<Toml> {
    if !target_path.exists() {
        return Ok(Toml::Table(Default::default()));
    }
    let text = fs::read_to_string(target_path)?;
    toml::from_str::<Toml>(&text).map_err(|e| {
        err(format!(
            "invalid {agent} config TOML {}: {e}",
            target_path.display()
        ))
    })
}

fn mcp_servers_mut<'a>(root: &'a mut Toml, agent: &str) -> Result<&'a mut toml::Table> {
    root.as_table_mut()
        .ok_or_else(|| err(format!("{agent} config root must be a TOML table")))?
        .entry("mcp_servers")
        .or_insert_with(|| Toml::Table(Default::default()))
        .as_table_mut()
        .ok_or_else(|| err(format!("{agent} mcp_servers must be a TOML table")))
}

fn write_toml(target_path: &Path, root: &Toml, description: &str) -> Result<()> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let out = toml::to_string_pretty(root)
        .map_err(|e| err(format!("failed to serialize {description}: {e}")))?;
    fs::write(target_path, out)?;
    Ok(())
}

fn json_mcp_server_to_codex_toml_table(
    v: &serde_json::Value,
) -> Result<toml::map::Map<String, Toml>> {
    let obj = v
        .as_object()
        .ok_or_else(|| err("each mcpServers entry must be a JSON object for Codex"))?;
    let mut out = toml::map::Map::new();

    let url = obj
        .get("url")
        .and_then(|u| u.as_str())
        .or_else(|| obj.get("serverUrl").and_then(|u| u.as_str()));

    let ty = obj.get("type").and_then(|t| t.as_str());
    let is_remote =
        url.is_some() || matches!(ty, Some("http" | "https" | "sse" | "streamable-http"));

    if is_remote {
        let Some(url) = url else {
            return Err(err(
                "remote MCP entry for Codex needs a string `url` (or `serverUrl`)",
            ));
        };
        out.insert("url".into(), Toml::String(url.to_string()));

        if let Some(h) = obj.get("headers").and_then(|x| x.as_object()) {
            let mut ht = toml::map::Map::new();
            for (k, v) in h {
                if let Some(s) = v.as_str() {
                    ht.insert(k.clone(), Toml::String(s.to_string()));
                }
            }
            if !ht.is_empty() {
                out.insert("http_headers".into(), Toml::Table(ht));
            }
        }
        return Ok(out);
    }

    let cmd = obj
        .get("command")
        .and_then(|c| c.as_str())
        .ok_or_else(|| err("Codex stdio MCP needs a string `command` (or use `url` for remote)"))?;
    out.insert("command".into(), Toml::String(cmd.to_string()));

    if let Some(args) = obj.get("args").and_then(|a| a.as_array()) {
        let arr: Vec<Toml> = args
            .iter()
            .map(|x| {
                Toml::String(match x {
                    serde_json::Value::String(s) => s.clone(),
                    _ => x.to_string(),
                })
            })
            .collect();
        if !arr.is_empty() {
            out.insert("args".into(), Toml::Array(arr));
        }
    }

    if let Some(env) = obj.get("env").and_then(|e| e.as_object()) {
        let mut et = toml::map::Map::new();
        for (k, v) in env {
            let s = match v {
                serde_json::Value::String(s) => s.clone(),
                // Non-string values (numbers, bools) are rendered via Display
                _ => v.to_string(),
            };
            et.insert(k.clone(), Toml::String(s));
        }
        if !et.is_empty() {
            out.insert("env".into(), Toml::Table(et));
        }
    }

    Ok(out)
}

/// Merge into Grok's native table and return only the names Kasetto wrote.
pub(super) fn merge_grok(
    servers: &serde_json::Map<String, serde_json::Value>,
    path: &Path,
    overwrite: bool,
    owned: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    let mut root = load_or_empty_toml(path, "Grok")?;
    let table = mcp_servers_mut(&mut root, "Grok")?;
    let mut written = BTreeSet::new();
    for (name, server) in servers {
        if table.contains_key(name) && !(overwrite && owned.contains(name)) {
            continue;
        }
        table.insert(name.clone(), Toml::Table(grok_server(name, server)?));
        written.insert(name.clone());
    }
    if !written.is_empty() {
        write_toml(path, &root, "Grok config.toml")?;
    }
    Ok(written)
}

fn grok_server(name: &str, server: &serde_json::Value) -> Result<toml::Table> {
    use serde_json::Value;
    let invalid = |key: &str| err(format!("invalid Grok MCP server {name}: {key}"));
    let obj = server
        .as_object()
        .ok_or_else(|| invalid("expected an object"))?;
    let mut out = toml::Table::new();
    let url = obj.get("url").or_else(|| obj.get("serverUrl"));
    let kind = obj.get("type").and_then(Value::as_str);
    let remote =
        url.is_some() || matches!(kind, Some("http" | "https" | "sse" | "streamable-http"));
    let (key, value, fields): (_, _, &[_]) = if remote {
        if kind == Some("sse") {
            out.insert("type".into(), Toml::String("sse".into()));
        }
        ("url", url, &["headers"])
    } else {
        ("command", obj.get("command"), &["args", "env", "cwd"])
    };
    let value = value
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| invalid(key))?;
    out.insert(key.into(), Toml::String(value.into()));
    for field in fields.iter().copied().chain(["enabled"]) {
        let Some(value) = obj.get(field) else {
            continue;
        };
        let valid = match field {
            "args" => value
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string)),
            "env" | "headers" => value
                .as_object()
                .is_some_and(|map| map.values().all(Value::is_string)),
            "enabled" => value.is_boolean(),
            _ => value.is_string(),
        };
        if !valid {
            return Err(invalid(field));
        }
        out.insert(
            field.into(),
            Toml::try_from(value).map_err(|_| invalid(field))?,
        );
    }
    Ok(out)
}
