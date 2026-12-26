//! Alta de servidores MCP: `mcp_add` (stdio o remoto, guardado en
//! `.agent/mcp.json`) y `mcp_create` (plantilla Python en `.agent/mcp`).

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::ext::{mcp_dir, valid_name};
use crate::tools::{Tool, Workspace};

use super::{ServerSpec, request_named, save};

pub struct McpAddTool {
    pub ws: Workspace,
}

impl Tool for McpAddTool {
    fn name(&self) -> &str {
        "mcp_add"
    }
    fn description(&self) -> &str {
        "Conecta un servidor MCP y lo guarda en .agent/mcp.json: stdio con `command` (+args/env) o remoto con `url` (+headers)."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "Nombre corto, p. ej. files"},
                "command": {"type": "string", "description": "Ejecutable para stdio"},
                "args": {"type": "array", "items": {"type": "string"}},
                "env": {"type": "object", "description": "Variables de entorno (stdio)"},
                "url": {"type": "string", "description": "Endpoint http(s) para remoto"},
                "headers": {"type": "object", "description": "Cabeceras HTTP (remoto)"}
            },
            "required": ["name"]
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let name = args["name"].as_str().unwrap_or("").trim();
        if !valid_name(name) {
            bail!("nombre inválido: usa snake_case");
        }
        let command = args["command"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty());
        let url = args["url"]
            .as_str()
            .map(str::trim)
            .filter(|u| !u.is_empty());
        match (command, url) {
            (Some(_), Some(_)) => bail!("usa `command` (stdio) o `url` (remoto), no ambos"),
            (None, None) => bail!("falta `command` (stdio) o `url` (remoto)"),
            _ => {}
        }
        let spec = ServerSpec {
            command: command.map(str::to_string),
            args: string_list(&args["args"]),
            env: string_map(&args["env"]),
            url: url.map(str::to_string),
            headers: string_map(&args["headers"]),
        };
        save(self.ws.root(), name, &spec)?;
        // El handshake no borra la configuración: si falla, el usuario la corrige.
        match request_named(self.ws.root(), name, "tools/list", json!({})) {
            Ok(value) => {
                let count = value["tools"].as_array().map(|a| a.len()).unwrap_or(0);
                Ok(format!(
                    "servidor MCP '{name}' ({}) conectado: {count} tool(s)",
                    spec.kind()
                ))
            }
            Err(err) => Ok(format!(
                "servidor MCP '{name}' guardado en .agent/mcp.json, pero no respondió: {err:#}"
            )),
        }
    }
}

pub struct McpCreateTool {
    pub ws: Workspace,
}

impl Tool for McpCreateTool {
    fn name(&self) -> &str {
        "mcp_create"
    }
    fn description(&self) -> &str {
        "Crea un servidor MCP en Python (.agent/mcp). Sin `code` genera una plantilla con la tool 'echo'."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string"},
                "code": {"type": "string", "description": "Código del servidor (opcional)"}
            },
            "required": ["name"]
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let name = args["name"].as_str().unwrap_or("").trim();
        if !valid_name(name) {
            bail!("nombre inválido: usa snake_case");
        }
        let dir = mcp_dir(self.ws.root());
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.py"));
        if path.exists() {
            bail!("ya existe el servidor MCP '{name}'");
        }
        let code = args["code"]
            .as_str()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or(MCP_SCAFFOLD);
        std::fs::write(&path, code)?;
        // Prueba real: handshake + tools/list.
        match request_named(self.ws.root(), name, "tools/list", json!({})) {
            Ok(value) => {
                let count = value["tools"].as_array().map(|a| a.len()).unwrap_or(0);
                Ok(format!(
                    "servidor MCP '{name}' creado y verificado ({count} tool(s)) en {}",
                    path.display()
                ))
            }
            Err(err) => {
                let _ = std::fs::remove_file(&path);
                Err(err.context("el servidor MCP no pasó el handshake"))
            }
        }
    }
}

fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn string_map(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

const MCP_SCAFFOLD: &str = r#"#!/usr/bin/env python3
"""Servidor MCP mínimo (stdio). Edita TOOLS para añadir capacidades.

Protocolo: JSON-RPC 2.0 por líneas. Métodos: initialize, tools/list, tools/call.
"""
import json, sys

TOOLS = [
    {
        "name": "echo",
        "description": "Devuelve el texto recibido (ejemplo).",
        "inputSchema": {
            "type": "object",
            "properties": {"text": {"type": "string"}},
            "required": ["text"],
        },
    }
]

def call(name, args):
    if name == "echo":
        return {"content": [{"type": "text", "text": str(args.get("text", ""))}]}
    raise ValueError("herramienta desconocida: " + name)

def handle(msg):
    method = msg.get("method")
    if method == "initialize":
        return {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                "serverInfo": {"name": "custom", "version": "0.1"}}
    if method == "tools/list":
        return {"tools": TOOLS}
    if method == "tools/call":
        params = msg.get("params") or {}
        return call(params.get("name"), params.get("arguments") or {})
    raise ValueError("método no soportado: " + str(method))

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    try:
        msg = json.loads(line)
    except json.JSONDecodeError:
        continue
    if "id" not in msg:
        continue
    try:
        result = handle(msg)
        reply = {"jsonrpc": "2.0", "id": msg["id"], "result": result}
    except Exception as exc:  # noqa: BLE001
        reply = {"jsonrpc": "2.0", "id": msg["id"],
                 "error": {"code": -32000, "message": str(exc)}}
    print(json.dumps(reply, ensure_ascii=False), flush=True)
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::python;
    use crate::mcp::{McpCallTool, servers};
    use crate::workspace_for_tests;
    use std::process::Command;

    fn has_python() -> bool {
        Command::new(python()).arg("--version").output().is_ok()
    }

    #[test]
    fn rechaza_sin_destino() {
        let ws = workspace_for_tests("mcp-sin-destino");
        let add = McpAddTool { ws };
        assert!(add.run(&json!({"name": "x"})).is_err());
        let both = McpAddTool {
            ws: workspace_for_tests("mcp-dos-destinos"),
        };
        assert!(
            both.run(&json!({"name": "x", "command": "echo", "url": "http://a"}))
                .is_err()
        );
    }

    #[test]
    fn guarda_un_servidor_remoto() {
        let ws = workspace_for_tests("mcp-remoto");
        let add = McpAddTool { ws: ws.clone() };
        let message = add
            .run(&json!({
                "name": "remoto",
                "url": "http://127.0.0.1:1/mcp",
                "headers": {"Authorization": "Bearer t"}
            }))
            .unwrap();
        assert!(message.contains("guardado"), "{message}");
        let all = servers(ws.root()).unwrap();
        let spec = all.get("remoto").expect("servidor guardado");
        assert_eq!(spec.kind(), "http");
        assert_eq!(spec.headers["Authorization"], "Bearer t");
    }

    #[test]
    fn servidor_stdio_responde_al_handshake() {
        if !has_python() {
            return;
        }
        let ws = workspace_for_tests("mcp-stdio");
        let create = McpCreateTool { ws: ws.clone() };
        let message = create.run(&json!({"name": "demo"})).unwrap();
        assert!(message.contains("1 tool"), "{message}");
        let call = McpCallTool { ws: ws.clone() };
        let out = call
            .run(&json!({"server": "demo", "tool": "echo", "arguments": {"text": "hola"}}))
            .unwrap();
        assert!(out.contains("hola"), "{out}");
    }
}
