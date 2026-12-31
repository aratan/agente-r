//! Agentes propios: coordinadores y subagentes definidos en `.agent/agents/`.
//!
//! Cada `<name>.md` tiene frontmatter simple (`role`, `when`, `write`, `shell`,
//! `delegate`) y un cuerpo con sus instrucciones. `delegate` los acepta por
//! nombre y el prompt de sistema los anuncia, igual que las skills.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::ext::valid_name;
use crate::models::Role;
use crate::tools::{Tool, Workspace};

pub fn agents_dir(root: &Path) -> PathBuf {
    root.join(".agent").join("agents")
}

/// Definición de un agente propio cargada de `.agent/agents/<name>.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDef {
    pub name: String,
    pub role: Role,
    pub when: String,
    pub write: Option<bool>,
    pub shell: Option<bool>,
    pub delegate: Option<bool>,
    pub body: String,
}

fn parse_bool(text: &str) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "true" | "si" | "sí" | "on" | "yes" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

fn parse(name: &str, text: &str) -> Option<AgentDef> {
    let rest = text.trim_start().strip_prefix("---")?;
    let rest = rest
        .strip_prefix("\r\n")
        .or_else(|| rest.strip_prefix('\n'))
        .unwrap_or(rest);
    let mut role = Role::Worker;
    let mut when = "(sin condición)".to_string();
    let mut write = None;
    let mut shell = None;
    let mut delegate = None;
    let mut offset = 0usize;
    let mut closed = false;
    let mut body = String::new();
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        if line.trim() == "---" {
            body = rest[offset..].trim().to_string();
            closed = true;
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_lowercase().as_str() {
            "role" => role = Role::parse(value).unwrap_or(Role::Worker),
            "when" if !value.is_empty() => when = value.to_string(),
            "write" => write = parse_bool(value),
            "shell" => shell = parse_bool(value),
            "delegate" => delegate = parse_bool(value),
            _ => {}
        }
    }
    if !closed {
        return None;
    }
    Some(AgentDef {
        name: name.to_string(),
        role,
        when,
        write,
        shell,
        delegate,
        body,
    })
}

/// Carga todos los agentes propios, ordenados por nombre.
pub fn load(root: &Path) -> Vec<AgentDef> {
    let dir = agents_dir(root);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut agents = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.extension().map(|e| e == "md").unwrap_or(false) {
            continue;
        }
        let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !valid_name(name) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(def) = parse(name, &text) {
            agents.push(def);
        }
    }
    agents.sort_by(|a, b| a.name.cmp(&b.name));
    agents
}

/// Busca un agente propio por nombre; `None` si no existe o el nombre no vale.
pub fn load_one(root: &Path, name: &str) -> Option<AgentDef> {
    let name = name.trim();
    if !valid_name(name) {
        return None;
    }
    let path = agents_dir(root).join(format!("{name}.md"));
    let text = std::fs::read_to_string(path).ok()?;
    parse(name, &text)
}

/// Índice de agentes propios para el prompt de sistema.
pub fn agents_index(root: &Path) -> String {
    let agents = load(root);
    if agents.is_empty() {
        return String::new();
    }
    let mut out = String::from("\nAgentes propios (delégalos por nombre con `delegate`):\n");
    for a in agents {
        out.push_str(&format!(
            "- {} (rol {}): {}\n",
            a.name,
            a.role.as_str(),
            a.when
        ));
    }
    out
}

pub struct AgentCreateTool {
    pub ws: Workspace,
}

impl Tool for AgentCreateTool {
    fn name(&self) -> &str {
        "agent_create"
    }
    fn description(&self) -> &str {
        "Crea o actualiza un agente propio (coordinador o subagente) en .agent/agents/<name>.md. El rol base elige modelo y herramientas; write/shell/delegate restringen lo que puede hacer."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "name": {"type": "string", "description": "snake_case, p. ej. orchestrator"},
                "role": {"type": "string", "enum": ["planner", "worker", "coder", "fast"]},
                "when": {"type": "string", "description": "cuándo debe usarse este agente"},
                "body": {"type": "string", "description": "instrucciones: qué hace, qué no hace y qué ficheros lee/escribe"},
                "write": {"type": "boolean", "description": "permite fs_write/fs_mkdir/fs_delete"},
                "shell": {"type": "boolean", "description": "permite ejecutar comandos de shell"},
                "delegate": {"type": "boolean", "description": "permite delegar en otros subagentes"}
            },
            "required": ["name", "when", "body"]
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let name = args["name"].as_str().unwrap_or("").trim().to_string();
        if !valid_name(&name) {
            bail!("nombre inválido: usa snake_case alfanumérico (máx 40)");
        }
        let role = match args["role"].as_str() {
            Some(text) => match Role::parse(text) {
                Some(role) => role,
                None => bail!("rol desconocido: {text} (planner|worker|coder|fast)"),
            },
            None => Role::Worker,
        };
        let when = args["when"].as_str().unwrap_or("").trim();
        let body = args["body"].as_str().unwrap_or("").trim();
        if when.is_empty() || body.is_empty() {
            bail!("`when` y `body` son obligatorios");
        }
        let mut text = format!("---\nname: {name}\nrole: {}\nwhen: {when}\n", role.as_str());
        for key in ["write", "shell", "delegate"] {
            if let Some(value) = args[key].as_bool() {
                text.push_str(&format!("{key}: {value}\n"));
            }
        }
        text.push_str(&format!("---\n\n{body}\n"));
        let dir = agents_dir(self.ws.root());
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.md"));
        std::fs::write(&path, text)?;
        Ok(format!(
            "agente '{name}' guardado en {}. Delegalo con delegate role={name}; aparece en el prompt de los próximos turnos.",
            path.display()
        ))
    }
}

pub struct AgentListTool {
    pub ws: Workspace,
}

impl Tool for AgentListTool {
    fn name(&self) -> &str {
        "agent_list"
    }
    fn description(&self) -> &str {
        "Lista los agentes propios de .agent/agents con su rol y permisos."
    }
    fn parameters(&self) -> Value {
        json!({"type": "object", "properties": {}})
    }
    fn run(&self, _args: &Value) -> Result<String> {
        let agents = load(self.ws.root());
        if agents.is_empty() {
            return Ok("No hay agentes propios todavía (puedes crear con agent_create).".into());
        }
        let flag = |v: Option<bool>| -> &'static str {
            match v {
                Some(true) => "sí",
                Some(false) => "no",
                None => "rol",
            }
        };
        let mut out = String::new();
        for a in agents {
            out.push_str(&format!(
                "- {} (rol {}; write {}, shell {}, delegate {}): {}\n",
                a.name,
                a.role.as_str(),
                flag(a.write),
                flag(a.shell),
                flag(a.delegate),
                a.when
            ));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crea_carga_y_lista_agentes() {
        let ws = crate::workspace_for_tests("agents-crea");
        let create = AgentCreateTool { ws: ws.clone() };
        create
            .run(&json!({
                "name": "reviewer",
                "role": "worker",
                "when": "cuando haya que revisar un diff",
                "body": "Revisa el diff y escribe APROBADO o los fallos.",
                "write": false,
                "shell": true,
                "delegate": false
            }))
            .unwrap();
        let def = load_one(ws.root(), "reviewer").expect("agente cargado");
        assert_eq!(def.role, Role::Worker);
        assert_eq!(def.write, Some(false));
        assert_eq!(def.shell, Some(true));
        assert_eq!(def.delegate, Some(false));
        assert!(def.body.contains("APROBADO"));
        assert!(agents_index(ws.root()).contains("reviewer"));
        let list = AgentListTool { ws: ws.clone() }.run(&json!({})).unwrap();
        assert!(list.contains("write no"), "{list}");
    }

    #[test]
    fn rechaza_nombre_y_rol_invalidos() {
        let ws = crate::workspace_for_tests("agents-ko");
        let create = AgentCreateTool { ws: ws.clone() };
        let malo = json!({"name": "mal nombre", "when": "x", "body": "y"});
        assert!(create.run(&malo).is_err());
        let rol = json!({"name": "ok", "role": "inventado", "when": "x", "body": "y"});
        assert!(create.run(&rol).is_err());
        assert!(load_one(ws.root(), "no-existe").is_none());
    }

    #[test]
    fn un_fichero_sin_frontmatter_se_ignora() {
        let ws = crate::workspace_for_tests("agents-meta");
        let dir = agents_dir(ws.root());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("suelto.md"), "texto sin cabecera").unwrap();
        assert!(load(ws.root()).is_empty());
    }
}
