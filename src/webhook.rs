//! Webhooks y eventos: entrada HTTP para disparar tareas y salida a una URL.
//!
//! Entrada (`agent --webhook`): escucha en `AGENT_WEBHOOK_ADDR` (por defecto
//! `127.0.0.1:8787`). `POST /hook` exige `AGENT_WEBHOOK_SECRET` en
//! `X-Webhook-Secret` o `Authorization: Bearer`; acepta texto plano o JSON
//! `{"goal": "...", "role": "worker"}`. Las cabeceras `X-Webhook-Id` e
//! `Idempotency-Key` deduplican reenvíos (se guardan en `.agent/webhook_events.json`),
//! así un corte de conexión con reintento no repite la tarea.
//! Salida: `notify(evento, texto)` envía JSON a `AGENT_WEBHOOK_URL` (token
//! opcional en `AGENT_WEBHOOK_TOKEN`) usando curl; nunca tumba el proceso.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::models::Role;
use crate::orchestra::Orchestra;

mod http;
mod notify;

pub use notify::notify;

const MAX_BODY: usize = 32 * 1024;
const QUEUE: usize = 32;
const SEEN_MAX: usize = 500;

#[derive(Debug, Clone)]
pub struct Event {
    pub id: String,
    pub goal: String,
    pub role: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Seen {
    id: String,
    at: u64,
}

/// Ids de eventos ya aceptados; sobrevive reinicios para deduplicar reintentos.
pub struct Store {
    path: PathBuf,
    seen: Vec<Seen>,
}

impl Store {
    fn open(root: &Path) -> Self {
        let path = root.join(".agent").join("webhook_events.json");
        let seen = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self { path, seen }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.seen.iter().any(|s| s.id == id)
    }

    fn record(&mut self, id: &str) {
        self.seen.push(Seen {
            id: id.to_string(),
            at: now_secs(),
        });
        if self.seen.len() > SEEN_MAX {
            let drop = self.seen.len() - SEEN_MAX;
            self.seen.drain(..drop);
        }
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("json.tmp");
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.seen)
            && std::fs::write(&tmp, bytes).is_ok()
        {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

pub fn addr_from_env() -> String {
    std::env::var("AGENT_WEBHOOK_ADDR")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "127.0.0.1:8787".to_string())
}

pub fn secret_from_env() -> Result<String> {
    std::env::var("AGENT_WEBHOOK_SECRET")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| anyhow::anyhow!("define AGENT_WEBHOOK_SECRET para arrancar --webhook"))
}

fn parse_event(raw: &str, key: Option<&str>) -> Result<Event> {
    let text = raw.trim();
    if text.is_empty() {
        bail!("el cuerpo del evento está vacío");
    }
    if text.len() > MAX_BODY {
        bail!("el evento supera {} bytes", MAX_BODY);
    }
    let (goal, role) = if text.starts_with('{') {
        let value: serde_json::Value =
            serde_json::from_str(text).context("JSON de evento no válido")?;
        let goal = value["goal"]
            .as_str()
            .or_else(|| value["task"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let role = value["role"].as_str().unwrap_or("worker").trim().to_string();
        (goal, role)
    } else {
        (text.to_string(), "worker".to_string())
    };
    if goal.is_empty() {
        bail!("el evento necesita `goal` o un texto plano");
    }
    if goal.chars().count() > 8000 {
        bail!("`goal` demasiado largo (máx. 8000 caracteres)");
    }
    let role = if role.is_empty() {
        "worker".to_string()
    } else {
        role
    };
    if role.len() > 40
        || !role
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        bail!("`role` no válido: worker, coder, planner, fast o un agente de .agent/agents");
    }
    let id = match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => {
            if k.len() > 200 || !k.chars().all(|c| c.is_ascii_graphic()) {
                bail!("id de evento no válido");
            }
            k.to_string()
        }
        None => next_id(),
    };
    Ok(Event { id, goal, role })
}

pub fn serve(orchestra: &Arc<Orchestra>, addr: &str, secret: &str) -> Result<()> {
    let secret = secret.trim();
    if secret.is_empty() {
        bail!("AGENT_WEBHOOK_SECRET está vacío");
    }
    if orchestra.model_for(Role::Worker).is_empty() {
        bail!(
            "no hay ningún modelo de chat instalado en {}; no se inicia el webhook",
            orchestra.backend().label()
        );
    }
    let listener = std::net::TcpListener::bind(addr)
        .with_context(|| format!("no se pudo escuchar en {addr}"))?;
    let local = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| addr.to_string());
    if !local.starts_with("127.") && !local.starts_with("[::1]") && !local.starts_with("localhost")
    {
        eprintln!("aviso: webhook fuera de loopback ({local}); protege el secreto");
    }
    println!("Webhook: POST http://{local}/hook · GET /health · log .agent/runs/events.log");
    let root = orchestra.workspace.root().to_path_buf();
    let (tx, rx) = sync_channel::<Event>(QUEUE);
    let worker_orch = Arc::clone(orchestra);
    let worker_root = root.clone();
    std::thread::spawn(move || {
        while let Ok(event) = rx.recv() {
            run_event(&worker_orch, &worker_root, &event);
        }
    });
    let mut store = Store::open(&root);
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        http::handle(&mut stream, secret, &mut store, &tx);
    }
    Ok(())
}

fn run_event(orchestra: &Arc<Orchestra>, root: &Path, event: &Event) {
    let started = Instant::now();
    let result = orchestra.spawn(
        1,
        &event.role,
        &event.goal,
        "Evento recibido por webhook.",
        orchestra.root_mandate(),
    );
    let body = match result {
        Ok(text) => format!("OK ({:.1}s)\n{text}\n", started.elapsed().as_secs_f64()),
        Err(err) => format!("ERROR ({:.1}s)\n{err:#}\n", started.elapsed().as_secs_f64()),
    };
    let goal = if event.goal.chars().count() > 120 {
        event.goal.chars().take(120).collect::<String>() + "…"
    } else {
        event.goal.clone()
    };
    println!("webhook {} · {} · {}", event.id, event.role, goal);
    let dir = root.join(".agent").join("runs");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("events.log"))
    {
        let _ = writeln!(
            file,
            "--- {} webhook {} [{}] {} ---\n{body}",
            now_secs(),
            event.id,
            event.role,
            event.goal
        );
    }
}

pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn next_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{millis}-{}", SEQ.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_texto_y_json() {
        let plain = parse_event("revisa el repo", None).unwrap();
        assert_eq!(plain.goal, "revisa el repo");
        assert_eq!(plain.role, "worker");
        let ev = parse_event(r#"{"goal":"arregla CI","role":"coder"}"#, Some("evt-1")).unwrap();
        assert_eq!(ev.id, "evt-1");
        assert_eq!(ev.role, "coder");
        assert!(parse_event("", None).is_err());
        assert!(parse_event(r#"{"role":"coder"}"#, None).is_err());
        assert!(parse_event(r#"{"goal":"x","role":"../mal"}"#, None).is_err());
    }

    #[test]
    fn idempotencia_persistente() {
        let dir = std::env::temp_dir().join(format!("agent-hook-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut store = Store::open(&dir);
        assert!(!store.contains("evt-1"));
        store.record("evt-1");
        assert!(store.contains("evt-1"));
        let reopened = Store::open(&dir);
        assert!(reopened.contains("evt-1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
