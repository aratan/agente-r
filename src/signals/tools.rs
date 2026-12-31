//! Herramientas para enviar, listar y esperar señales de coordinación.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::SignalState;
use crate::orchestra::Orchestra;
use crate::tools::Tool;

pub struct SignalSendTool {
    pub orch: Arc<Orchestra>,
    pub from: String,
}

impl Tool for SignalSendTool {
    fn name(&self) -> &str {
        "signal_send"
    }
    fn description(&self) -> &str {
        "Envía una señal a otro involucrado (por defecto al coordinador) para avisar del estado de una tarea o dejar una nota. El mensaje se recorta a 2000 caracteres."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "to": {"type": "string", "description": "destinatario (por defecto coordinador)"},
                "task": {"type": "string", "description": "id de tarea (por defecto manual)"},
                "state": {"type": "string", "enum": ["pendiente", "en_curso", "terminada", "fallida"]},
                "message": {"type": "string", "description": "qué quieres avisar"}
            },
            "required": ["message"]
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let message = args["message"].as_str().map(str::trim).unwrap_or("");
        if message.is_empty() {
            bail!("falta el parámetro 'message'");
        }
        let to = args["to"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("coordinador");
        let task = args["task"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("manual");
        let state = match args["state"].as_str() {
            Some(text) => match SignalState::parse(text) {
                Some(state) => state,
                None => bail!("estado desconocido: {text}"),
            },
            None => SignalState::Running,
        };
        let signal = self
            .orch
            .signals
            .send(task, &self.from, to, state, message);
        Ok(format!("señal enviada: {}", signal.line()))
    }
}

pub struct SignalListTool {
    pub orch: Arc<Orchestra>,
}

impl Tool for SignalListTool {
    fn name(&self) -> &str {
        "signal_list"
    }
    fn description(&self) -> &str {
        "Lista las señales de coordinación (opcionalmente filtradas por tarea) para ver qué está pendiente, en curso o terminado."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "task": {"type": "string", "description": "id de tarea (opcional)"}
            }
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let task = args["task"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let list = self.orch.signals.list(task);
        if list.is_empty() {
            return Ok("No hay señales.".into());
        }
        let mut out = String::new();
        for signal in list {
            out.push_str(&signal.line());
            out.push('\n');
        }
        Ok(out)
    }
}

pub struct SignalWaitTool {
    pub orch: Arc<Orchestra>,
}

impl Tool for SignalWaitTool {
    fn name(&self) -> &str {
        "signal_wait"
    }
    fn description(&self) -> &str {
        "Espera hasta que llegue una señal nueva que encaje con los filtros (tarea, estado, posterior a seq). Devuelve la señal o dice si venció el plazo."
    }
    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "after": {"type": "integer", "description": "espera señales con seq mayor que este número (defecto 0)"},
                "task": {"type": "string", "description": "id de tarea (opcional)"},
                "state": {"type": "string", "enum": ["pendiente", "en_curso", "terminada", "fallida"]},
                "timeout_secs": {"type": "integer", "description": "plazo en segundos, 1..300 (defecto 30)"}
            }
        })
    }
    fn run(&self, args: &Value) -> Result<String> {
        let after = args["after"].as_u64().unwrap_or(0) as usize;
        let task = args["task"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let state = match args["state"].as_str() {
            Some(text) => match SignalState::parse(text) {
                Some(state) => Some(state),
                None => bail!("estado desconocido: {text}"),
            },
            None => None,
        };
        let secs = args["timeout_secs"]
            .as_u64()
            .unwrap_or(30)
            .clamp(1, 300);
        match self
            .orch
            .signals
            .wait(after, task, state, Duration::from_secs(secs))
        {
            Some(signal) => Ok(format!("señal recibida: {}", signal.line())),
            None => Ok(format!("sin señales nuevas en {secs}s")),
        }
    }
}
