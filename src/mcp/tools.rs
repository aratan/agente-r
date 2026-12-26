//! Herramientas MCP de lectura y uso: listar servidores, ver sus tools y
//! llamarlas. Las de alta de servidores viven en `manage.rs`.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::tools::{Tool, Workspace};

use super::{label, render, request_named, servers};

pub struct McpServersTool {
    pub ws: Workspace,
}

impl Tool for McpServersTool {
    fn name(&self) -> &str {
        "mcp_servers"
    }
    fn description(&self) -> &str {
        "Lista los servidores MCP disponibles: los de .agent/mcp.json (stdio o remotos) y los Python de .agent/mcp."
    }
    fn parameters(&self) -> Value {
        json!({ "type": "object", "properties": {} })
    }
    fn run(&self, _args: &Value) -> Result<String> {
        let all = servers(self.ws.root())?;
        if all.is_empty() {
            return Ok(
                "No hay servidores MCP. Añade uno con mcp_add (command o url) o mcp_create."
                    .to_string(),
            );
        }
        Ok(all
            .iter()
            .map(|(name, spec)| label(name, spec))
            .collect::<Vec<_>>()
            .join("\n"))
    }
}

pub struct McpToolsTool {
    pub ws: Workspace,
}

impl Tool for McpToolsTool {
    fn name(&self) -> &str {
        "mcp_tools"
    }
    fn description(&self) -> &str {
        "Lista las herramientas que expone un servidor MCP."
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {"server": {"type": "string"}}, "required": ["server"]})
    }
    fn run(&self, args: &Value) -> Result<String> {
        let server = args["server"].as_str().unwrap_or("").trim();
        let value = request_named(self.ws.root(), server, "tools/list", json!({}))?;
        let Some(tools) = value["tools"].as_array() else {
            return Ok(format!("{server}: sin herramientas"));
        };
        let mut out = String::new();
        for tool in tools {
            out.push_str(&format!(
                "- {}: {}\n",
                tool["name"].as_str().unwrap_or("?"),
                tool["description"].as_str().unwrap_or("")
            ));
        }
        Ok(out)
    }
}

pub struct McpCallTool {
    pub ws: Workspace,
}

impl Tool for McpCallTool {
    fn name(&self) -> &str {
        "mcp_call"
    }
    fn description(&self) -> &str {
        "Llama a una herramienta de un servidor MCP (stdio o remoto)."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "server": {"type": "string"},
                "tool": {"type": "string"},
                "arguments": {"type": "object"}
            },
            "required": ["server", "tool"]
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let server = args["server"].as_str().unwrap_or("").trim();
        let tool = args["tool"].as_str().unwrap_or("").trim();
        if tool.is_empty() {
            bail!("falta `tool`");
        }
        let arguments = match &args["arguments"] {
            Value::Object(_) => args["arguments"].clone(),
            _ => json!({}),
        };
        let value = request_named(
            self.ws.root(),
            server,
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )?;
        Ok(render(&value))
    }
}
