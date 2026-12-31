//! Señales entre coordinador y subagentes: estado por tarea y avisos de
//! inicio/fin (`pendiente`, `en_curso`, `terminada`, `fallida`).
//!
//! `delegate` las emite automáticamente; además hay herramientas para enviar
//! señales a mano (`signal_send`), listarlas (`signal_list`) y esperar una
//! concreta (`signal_wait`).

use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

mod session;
mod tools;

pub use tools::{SignalListTool, SignalSendTool, SignalWaitTool};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalState {
    /// Tarea asignada, aún no empieza.
    Pending,
    /// El subagente ya está trabajando.
    Running,
    /// El subagente terminó y dejó su solución.
    Done,
    /// El subagente o el reparto falló.
    Failed,
}

impl SignalState {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "pendiente" | "asignada" | "pending" => Some(Self::Pending),
            "en_curso" | "iniciada" | "running" => Some(Self::Running),
            "terminada" | "terminado" | "done" | "finished" => Some(Self::Done),
            "fallida" | "fallido" | "failed" | "error" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pendiente",
            Self::Running => "en_curso",
            Self::Done => "terminada",
            Self::Failed => "fallida",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Signal {
    pub seq: usize,
    pub task: String,
    pub from: String,
    pub to: String,
    pub state: SignalState,
    pub message: String,
}

impl Signal {
    pub fn line(&self) -> String {
        format!(
            "#{} [{}] {} {}→{}: {}",
            self.seq,
            self.state.as_str(),
            self.task,
            self.from,
            self.to,
            self.message
        )
    }
}

/// Registro en memoria de señales; los hilos esperan con `wait`.
pub struct Signals {
    inner: Mutex<Vec<Signal>>,
    /// Peticiones del usuario recordadas durante la sesión.
    user: Mutex<Vec<String>>,
    cv: Condvar,
}

impl Default for Signals {
    fn default() -> Self {
        Self::new()
    }
}

impl Signals {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Vec::new()),
            user: Mutex::new(Vec::new()),
            cv: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Signal>> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Añade una señal y despierta a quien esté esperando.
    pub fn send(
        &self,
        task: &str,
        from: &str,
        to: &str,
        state: SignalState,
        message: &str,
    ) -> Signal {
        let mut events = self.lock();
        let signal = Signal {
            seq: events.len() + 1,
            task: task.to_string(),
            from: from.to_string(),
            to: to.to_string(),
            state,
            message: truncate(message, 4000),
        };
        events.push(signal.clone());
        self.cv.notify_all();
        signal
    }

    /// Registra una tarea asignada al subagente y devuelve su id (`tN`).
    pub fn assign(&self, to: &str, goal: &str) -> String {
        let seq = self.lock().len() + 1;
        let task = format!("t{seq}");
        self.send(&task, "coordinador", to, SignalState::Pending, goal);
        task
    }

    pub fn start(&self, task: &str, agent: &str) {
        self.send(
            task,
            agent,
            "coordinador",
            SignalState::Running,
            "empieza la tarea",
        );
    }

    pub fn finish(&self, task: &str, agent: &str, result: &str) {
        self.send(task, agent, "coordinador", SignalState::Done, result);
    }

    pub fn fail(&self, task: &str, agent: &str, error: &str) {
        self.send(task, agent, "coordinador", SignalState::Failed, error);
    }

    /// Todas las señales, opcionalmente filtradas por tarea.
    pub fn list(&self, task: Option<&str>) -> Vec<Signal> {
        self.lock()
            .iter()
            .filter(|s| task.map(|t| s.task == t).unwrap_or(true))
            .cloned()
            .collect()
    }

    /// Espera la primera señal posterior a `after` (seq) que encaje con los
    /// filtros. Devuelve `None` si vence el plazo.
    pub fn wait(
        &self,
        after: usize,
        task: Option<&str>,
        state: Option<SignalState>,
        timeout: Duration,
    ) -> Option<Signal> {
        let deadline = Instant::now() + timeout;
        let mut events = self.lock();
        loop {
            if let Some(found) = events.iter().find(|s| {
                s.seq > after
                    && task.map(|t| s.task == t).unwrap_or(true)
                    && state.map(|st| s.state == st).unwrap_or(true)
            }) {
                return Some(found.clone());
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            let (guard, _) = self.cv.wait_timeout(events, left).ok()?;
            events = guard;
        }
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.trim().to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str("\n… (recortado)");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ciclo_de_vida_de_una_tarea() {
        let signals = Signals::new();
        let task = signals.assign("implementer", "arreglar el bug");
        signals.start(&task, "implementer");
        signals.finish(&task, "implementer", "parche aplicado");
        let list = signals.list(Some(&task));
        let states: Vec<&str> = list.iter().map(|s| s.state.as_str()).collect();
        assert_eq!(states, vec!["pendiente", "en_curso", "terminada"]);
        assert_eq!(list[0].from, "coordinador");
        assert_eq!(list[2].message, "parche aplicado");
        assert!(signals.list(Some("otra")).is_empty());
    }

    #[test]
    fn espera_encuentra_la_senal_o_vence() {
        let signals = Signals::new();
        let task = signals.assign("reviewer", "revisar");
        signals.start(&task, "reviewer");
        let found = signals
            .wait(
                1,
                Some(&task),
                Some(SignalState::Running),
                Duration::from_millis(100),
            )
            .expect("señal en curso");
        assert_eq!(found.seq, 2);
        // Ya no hay más señales: espera corta y devuelve None.
        let none = signals.wait(2, Some(&task), None, Duration::from_millis(20));
        assert!(none.is_none());
    }
}
