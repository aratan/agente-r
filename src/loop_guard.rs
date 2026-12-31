//! Detección de bucles de un agente: si repite la misma llamada con los mismos
//! argumentos (y el mismo resultado), se detiene para avisar al coordinador.

use crate::provider::ToolCall;

/// Llamadas seguidas idénticas antes de cortar.
pub const SAME_CALL_LIMIT: usize = 3;
/// Veces que se repite la misma llamada con el mismo resultado en la ventana.
pub const SAME_OUTPUT_LIMIT: usize = 3;
/// Tamaño de la ventana de resultados recientes.
const WINDOW: usize = 8;
/// Herramientas de espera: repetirlas es legítimo (sondeo con plazo).
const EXEMPT: &[&str] = &["signal_wait"];

#[derive(Debug, Clone)]
pub struct LoopDetected {
    pub call: String,
    pub args: String,
    pub times: usize,
    /// `true` si además repitió el mismo resultado.
    pub same_output: bool,
}

impl LoopDetected {
    /// Mensaje para el agente y para la señal de tarea fallida.
    pub fn message(&self) -> String {
        let detail = if self.same_output {
            format!(
                "la llamada `{}` con los mismos argumentos repite el mismo resultado {} veces",
                self.call, self.times
            )
        } else {
            format!(
                "la llamada `{}` con los mismos argumentos se repite {} veces seguidas",
                self.call, self.times
            )
        };
        format!(
            "bucle detectado: {detail} (argumentos: {}). La tarea queda sin completar; \
             cambia de enfoque, divide la tarea o pide más contexto antes de repetirla.",
            self.args
        )
    }
}

pub struct LoopGuard {
    last_call: Option<String>,
    consecutive: usize,
    recent: Vec<(String, String)>,
}

impl Default for LoopGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl LoopGuard {
    pub fn new() -> Self {
        Self {
            last_call: None,
            consecutive: 0,
            recent: Vec::new(),
        }
    }

    /// Comprueba la llamada antes de ejecutarla.
    pub fn before(&mut self, call: &ToolCall) -> Option<LoopDetected> {
        if exempt(&call.name) {
            return None;
        }
        let fp = fingerprint(call);
        if self.last_call.as_deref() == Some(fp.as_str()) {
            self.consecutive += 1;
        } else {
            self.consecutive = 1;
            self.last_call = Some(fp);
        }
        if self.consecutive >= SAME_CALL_LIMIT {
            return Some(LoopDetected {
                call: call.name.clone(),
                args: snippet(&call.args),
                times: self.consecutive,
                same_output: false,
            });
        }
        None
    }

    /// Comprueba el resultado recién obtenido: misma llamada y misma salida.
    pub fn after(&mut self, call: &ToolCall, output: &str) -> Option<LoopDetected> {
        if exempt(&call.name) {
            return None;
        }
        let fp = fingerprint(call);
        let out = key(output);
        let times = self
            .recent
            .iter()
            .filter(|(f, o)| *f == fp && *o == out)
            .count()
            + 1;
        self.recent.push((fp, out));
        if self.recent.len() > WINDOW {
            self.recent.remove(0);
        }
        if times >= SAME_OUTPUT_LIMIT {
            return Some(LoopDetected {
                call: call.name.clone(),
                args: snippet(&call.args),
                times,
                same_output: true,
            });
        }
        None
    }
}

fn exempt(name: &str) -> bool {
    EXEMPT.contains(&name)
}

fn fingerprint(call: &ToolCall) -> String {
    format!("{}:{}", call.name, call.args)
}

fn snippet(args: &serde_json::Value) -> String {
    let text = args.to_string();
    if text.chars().count() > 160 {
        let cut: String = text.chars().take(160).collect();
        format!("{cut}…")
    } else {
        text
    }
}

fn key(output: &str) -> String {
    output.chars().take(1200).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(name: &str, args: serde_json::Value) -> ToolCall {
        ToolCall {
            id: "c".into(),
            name: name.into(),
            args,
        }
    }

    #[test]
    fn corta_llamadas_identicas_seguidas() {
        let mut guard = LoopGuard::new();
        let c = call("shell", json!({"command": "ls"}));
        assert!(guard.before(&c).is_none());
        assert!(guard.before(&c).is_none());
        let hit = guard.before(&c).expect("tercera seguida es bucle");
        assert_eq!(hit.times, 3);
        assert!(hit.message().contains("sin completar"));
        // Otro argumento no cuenta como repetición.
        let otro = call("shell", json!({"command": "pwd"}));
        assert!(guard.before(&otro).is_none());
    }

    #[test]
    fn corta_misma_llamada_y_mismo_resultado_intercalada() {
        let mut guard = LoopGuard::new();
        let a = call("fs_read", json!({"path": "a.rs"}));
        let b = call("fs_write", json!({"path": "a.rs", "content": "x"}));
        assert!(guard.before(&a).is_none());
        assert!(guard.after(&a, "contenido").is_none());
        assert!(guard.before(&b).is_none());
        assert!(guard.after(&b, "ok").is_none());
        assert!(guard.before(&a).is_none());
        assert!(guard.after(&a, "contenido").is_none());
        assert!(guard.before(&b).is_none());
        assert!(guard.after(&b, "ok").is_none());
        assert!(guard.before(&a).is_none());
        let hit = guard
            .after(&a, "contenido")
            .expect("tercer resultado igual");
        assert!(hit.same_output);
        assert_eq!(hit.times, 3);
    }

    #[test]
    fn no_corta_progreso_con_resultados_distintos() {
        let mut guard = LoopGuard::new();
        let test = call("shell", json!({"command": "cargo test"}));
        let edit = call("fs_write", json!({"path": "a.rs", "content": "y"}));
        assert!(guard.before(&test).is_none());
        assert!(guard.after(&test, "3 fallos").is_none());
        assert!(guard.before(&edit).is_none());
        assert!(guard.after(&edit, "ok").is_none());
        assert!(guard.before(&test).is_none());
        assert!(guard.after(&test, "1 fallo").is_none());
        assert!(guard.before(&edit).is_none());
        assert!(guard.after(&edit, "ok").is_none());
        assert!(guard.before(&test).is_none());
        assert!(guard.after(&test, "ok").is_none());
        // signal_wait repetido no es bucle.
        let wait = call("signal_wait", json!({"timeout_secs": 5}));
        for _ in 0..5 {
            assert!(guard.before(&wait).is_none());
            assert!(guard.after(&wait, "sin señales").is_none());
        }
    }
}
