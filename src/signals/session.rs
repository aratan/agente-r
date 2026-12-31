//! Memoria de sesión del coordinador: peticiones del usuario y respuestas de
//! los subagentes, para que sigan disponibles aunque se recorte el historial.

use super::{SignalState, Signals};

const USER_KEEP: usize = 5;
const USER_CHARS: usize = 1500;
const TASK_KEEP: usize = 15;
const BLOCK_CHARS: usize = 30_000;

impl Signals {
    /// Guarda la petición del usuario de este turno (deduplica seguidas).
    pub fn remember_user(&self, input: &str) {
        let text = input.trim();
        if text.is_empty() {
            return;
        }
        let mut user = self.user.lock().unwrap_or_else(|p| p.into_inner());
        if user.last().map(|last| last == text).unwrap_or(false) {
            return;
        }
        user.push(super::truncate(text, USER_CHARS));
        if user.len() > USER_KEEP {
            let drop = user.len() - USER_KEEP;
            user.drain(..drop);
        }
    }

    /// Bloque con las peticiones del usuario recordadas en la sesión.
    pub fn user_block(&self) -> String {
        let user = self.user.lock().unwrap_or_else(|p| p.into_inner());
        if user.is_empty() {
            return String::new();
        }
        let mut out = String::from("Petición del usuario en esta sesión:\n");
        for (i, text) in user.iter().enumerate() {
            if user.len() > 1 {
                out.push_str(&format!("{}. {text}\n", i + 1));
            } else {
                out.push_str(text);
                out.push('\n');
            }
        }
        out
    }

    /// Bloque completo para el coordinador: petición del usuario y resultado
    /// de cada tarea delegada en esta sesión (incluidas las repetidas).
    pub fn session_block(&self) -> String {
        let mut out = self.user_block();
        let events = self.list(None);
        if events.is_empty() {
            return out;
        }
        let mut tasks: Vec<TaskView> = Vec::new();
        for ev in events {
            match tasks.iter_mut().find(|t| t.id == ev.task) {
                Some(task) => {
                    task.state = ev.state;
                    task.message = ev.message;
                }
                None => tasks.push(TaskView {
                    id: ev.task,
                    agent: ev.to,
                    goal: if ev.from == "coordinador" {
                        ev.message.clone()
                    } else {
                        String::new()
                    },
                    state: ev.state,
                    message: if ev.from == "coordinador" {
                        String::new()
                    } else {
                        ev.message
                    },
                }),
            }
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("Respuestas de subagentes en esta sesión:\n");
        let omitted = tasks.len().saturating_sub(TASK_KEEP);
        if omitted > 0 {
            out.push_str(&format!(
                "({omitted} tarea(s) anteriores omitidas; usa signal_list para verlas)\n"
            ));
        }
        for task in tasks.iter().skip(omitted) {
            out.push_str(&format!(
                "- [{}] → {} · {}",
                task.id,
                task.agent,
                task.state.as_str()
            ));
            if !task.goal.is_empty() {
                out.push_str(&format!("\n  encargo: {}", task.goal));
            }
            if !task.message.is_empty() {
                out.push_str(&format!("\n  respuesta: {}", task.message));
            }
            out.push('\n');
        }
        super::truncate(&out, BLOCK_CHARS)
    }

    /// Olvida la sesión: señales y peticiones (`/new`).
    pub fn reset_session(&self) {
        self.lock().clear();
        self.user.lock().unwrap_or_else(|p| p.into_inner()).clear();
    }
}

struct TaskView {
    id: String,
    agent: String,
    goal: String,
    state: SignalState,
    message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn recuerda_peticiones_y_respuestas() {
        let signals = Signals::new();
        signals.remember_user("arregla el bug del login");
        signals.remember_user("arregla el bug del login");
        signals.remember_user("ahora añade pruebas");
        let user = signals.user_block();
        assert!(user.contains("arregla el bug del login"), "{user}");
        assert!(user.contains("ahora añade pruebas"), "{user}");
        assert_eq!(user.matches("arregla el bug del login").count(), 1);

        let t1 = signals.assign("implementer", "parchear login");
        signals.finish(&t1, "implementer", "parche aplicado");
        let t2 = signals.assign("implementer", "faltan pruebas");
        signals.fail(&t2, "implementer", "timeout");
        let block = signals.session_block();
        assert!(block.contains("parchear login"), "{block}");
        assert!(block.contains("parche aplicado"), "{block}");
        assert!(block.contains("faltan pruebas"), "{block}");
        assert!(block.contains("timeout"), "{block}");
        assert!(block.contains("terminada"), "{block}");
        assert!(block.contains("fallida"), "{block}");

        signals.reset_session();
        assert!(signals.session_block().is_empty());
        assert!(signals.list(None).is_empty());
        assert!(
            signals
                .wait(0, None, None, Duration::from_millis(10))
                .is_none()
        );
    }
}
