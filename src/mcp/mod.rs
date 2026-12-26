//! Servidores MCP (Model Context Protocol): transporte **stdio** (un comando
//! local) y **remoto** (Streamable HTTP, con respuesta JSON o SSE).
//!
//! La configuración vive en `.agent/mcp.json`:
//!
//! ```json
//! { "servers": {
//!     "files":  { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem", "."] },
//!     "remoto": { "url": "https://ejemplo.com/mcp", "headers": { "Authorization": "Bearer ..." } }
//! } }
//! ```
//!
//! Los servidores Python antiguos de `.agent/mcp/*.py` siguen funcionando: se
//! registran como stdio con `python3 <fichero>`.

mod manage;
mod remote;
mod stdio;
mod tools;

pub use manage::{McpAddTool, McpCreateTool};
pub use tools::{McpCallTool, McpServersTool, McpToolsTool};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Versión de protocolo que anunciamos en el handshake.
pub const PROTOCOL: &str = "2025-06-18";

/// Un servidor MCP. `url` lo hace remoto; si no, necesita `command`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
}

impl ServerSpec {
    /// Etiqueta corta del transporte, para listar servidores.
    pub fn kind(&self) -> &'static str {
        if self.url.is_some() { "http" } else { "stdio" }
    }

    fn target(&self) -> String {
        match (&self.url, &self.command) {
            (Some(url), _) => url.clone(),
            (None, Some(command)) => {
                let mut line = command.clone();
                for arg in &self.args {
                    line.push(' ');
                    line.push_str(arg);
                }
                line
            }
            (None, None) => "(sin command ni url)".to_string(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct Config {
    #[serde(default)]
    servers: BTreeMap<String, ServerSpec>,
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join(".agent").join("mcp.json")
}

/// Servidores declarados en `.agent/mcp.json` más los Python heredados.
pub fn servers(root: &Path) -> Result<BTreeMap<String, ServerSpec>> {
    let mut all = load(root)?;
    let dir = crate::ext::mcp_dir(root);
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_py = path.extension().map(|e| e == "py").unwrap_or(false);
            let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            if !is_py || stem == "client" {
                continue;
            }
            all.entry(stem).or_insert_with(|| ServerSpec {
                command: Some(crate::ext::python().to_string()),
                args: vec![path.display().to_string()],
                ..Default::default()
            });
        }
    }
    Ok(all)
}

fn load(root: &Path) -> Result<BTreeMap<String, ServerSpec>> {
    let path = config_path(root);
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("no se pudo leer {}", path.display()))?;
    if text.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let config: Config = serde_json::from_str(&text)
        .with_context(|| format!("{} no es JSON válido", path.display()))?;
    Ok(config.servers)
}

/// Añade (o reemplaza) un servidor en `.agent/mcp.json`.
pub fn save(root: &Path, name: &str, spec: &ServerSpec) -> Result<()> {
    let path = config_path(root);
    let mut all = load(root)?;
    all.insert(name.to_string(), spec.clone());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = json!({ "servers": all });
    std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&body)?))?;
    Ok(())
}

/// Handshake + una llamada a un servidor por nombre.
pub fn request_named(root: &Path, name: &str, method: &str, params: Value) -> Result<Value> {
    let all = servers(root)?;
    let spec = all.get(name).ok_or_else(|| {
        anyhow::anyhow!("no existe el servidor MCP '{name}' (añádelo con mcp_add o mcp_create)")
    })?;
    request(spec, method, params)
}

/// Handshake + una llamada al servidor descrito por `spec`.
pub fn request(spec: &ServerSpec, method: &str, params: Value) -> Result<Value> {
    if spec.url.is_some() {
        remote::request(spec, method, params)
    } else {
        stdio::request(spec, method, params)
    }
}

pub(crate) fn init_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL,
        "capabilities": {},
        "clientInfo": { "name": "agent", "version": env!("CARGO_PKG_VERSION") },
    })
}

/// Extrae `result` o convierte `error` en un fallo legible.
pub(crate) fn reply(value: Value) -> Result<Value> {
    if let Some(error) = value.get("error").filter(|e| !e.is_null()) {
        let message = error["message"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| error.to_string());
        bail!("MCP: {message}");
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

/// Resume la llamada a una herramienta MCP como texto.
pub(crate) fn render(value: &Value) -> String {
    let Some(items) = value["content"].as_array() else {
        return value.to_string();
    };
    let mut out = String::new();
    for item in items {
        let text = item["text"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| item.to_string());
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&text);
    }
    if value["isError"].as_bool().unwrap_or(false) {
        out.push_str("\n[la herramienta MCP informó de un error]");
    }
    out
}

/// Nombre de fichero corto para mostrar en listados.
pub(crate) fn label(name: &str, spec: &ServerSpec) -> String {
    format!("- {name} ({}) → {}", spec.kind(), spec.target())
}
