//! Estado de la app del TUI en el hilo principal: historial del chat, el
//! trabajo en vuelo (Job/Msg) y el historial de actividad compartido.
//!
//! El buffer de entrada vive en [`crate::tui::input`] y la clasificación de
//! comandos en [`crate::tui::commands`]; aquí se reexportan para que el resto
//! use una sola ruta.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub use crate::tui::commands::{Command, classify};
pub use crate::tui::input::Input;

/// Roles de entrada del historial: quién habla y cómo se pinta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Error,
    System,
}

/// Una entrada del historial del chat.
#[derive(Debug, Clone)]
pub struct Entry {
    pub role: Role,
    pub text: String,
}

impl Entry {
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            text: text.into(),
        }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            text: text.into(),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            role: Role::Error,
            text: text.into(),
        }
    }

    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: Role::System,
            text: text.into(),
        }
    }
}

/// Trabajo que el hilo principal envía al worker por el canal de entrada.
pub enum Job {
    /// Turno normal del agente.
    Turn(String),
    /// `/new`: limpia el historial del agente.
    New,
    /// `/improve`: auto-mejora acotada.
    Improve,
    /// `/code [on|off]`.
    Code(String),
    /// `/model <nombre>`.
    Model(String),
    /// `/provider ...`: resto del comando.
    Provider(String),
    /// `/goal <texto>`.
    Goal(String),
    /// `/info`: hardware, modelos y estado.
    Info,
    /// `/models`: catálogo del servidor.
    Models,
    /// `/memory`: últimos recuerdos.
    Memory,
}

/// Respuestas del worker (y del lector de stderr) hacia el hilo principal.
pub enum Msg {
    /// Línea de actividad capturada del stderr del agente.
    Activity(String),
    /// Texto de resultado de un comando, para el historial.
    Info(String),
    /// Respuesta de un turno normal, para el historial.
    Reply(String),
    /// Error, para el historial.
    Error(String),
    /// El modelo activo cambió: actualiza la cabecera.
    ModelChanged(String),
    /// Un trabajo terminó: quita el indicador de ocupado.
    Done,
    /// El worker terminó su bucle.
    WorkerStopped,
}

/// Historial de actividad compartido entre el lector de stderr y la UI.
pub type ActivityLog = Arc<Mutex<VecDeque<String>>>;

/// Límite de líneas de actividad conservadas (se descarta la más antigua).
pub const ACTIVITY_LIMIT: usize = 200;

/// Inserta una línea manteniendo el tope: descarta la más antigua al crecer.
pub fn push_activity(log: &ActivityLog, line: String) {
    if let Ok(mut queue) = log.lock() {
        if queue.len() >= ACTIVITY_LIMIT {
            queue.pop_front();
        }
        queue.push_back(line);
    }
}

/// Copia las líneas retenidas, de la más antigua a la más nueva.
pub fn activity_lines(log: &ActivityLog) -> Vec<String> {
    log.lock()
        .map(|queue| queue.iter().cloned().collect())
        .unwrap_or_default()
}

/// Clampa el desplazamiento hacia arriba desde el final del historial:
/// nunca negativo y nunca por encima de lo que hay que esconder.
pub fn clamp_scroll(scroll: usize, total_lines: usize, visible: usize) -> usize {
    let max = total_lines.saturating_sub(visible);
    scroll.min(max)
}

/// Estado de la app en el hilo principal.
pub struct App {
    pub entries: Vec<Entry>,
    pub input: Input,
    /// Última línea de actividad del agente (franja de estado).
    pub activity: String,
    /// Etiqueta del backend para la cabecera.
    pub backend_label: String,
    /// Modelo activo para la cabecera.
    pub model: String,
    /// Trabajos en vuelo (encolados o ejecutándose): >0 muestra ocupado.
    pub pending: usize,
    /// Líneas que se ocultan por arriba (0 = pegado al final).
    pub scroll: usize,
    /// Pide salir (Ctrl+C/Ctrl+D o `/exit`).
    pub quit: bool,
    /// Contenido del overlay `/log` cuando está abierto.
    pub log: Option<Vec<String>>,
    /// Datos del panel de recursos (MCP, skills y agenda).
    pub panel: crate::tui::panel::Snapshot,
    /// El panel de recursos está visible (Ctrl+B lo alterna).
    pub show_panel: bool,
    /// Contadores de la sesión: tokens, tiempo y sueldo.
    pub stats: crate::tui::stats::Stats,
}

impl App {
    /// App inicial con la entrada de bienvenida y el modelo activo.
    pub fn new(backend_label: &str, model: &str) -> Self {
        Self {
            entries: vec![Entry::system(
                "Bienvenido al TUI · escribe tu petición y pulsa Enter\n\
                 /help lista comandos · /log actividad · Ctrl+C sale",
            )],
            input: Input::new(),
            activity: String::new(),
            backend_label: backend_label.to_string(),
            model: model.to_string(),
            pending: 0,
            scroll: 0,
            quit: false,
            log: None,
            panel: crate::tui::panel::Snapshot::default(),
            show_panel: true,
            stats: crate::tui::stats::Stats::default(),
        }
    }

    pub fn busy(&self) -> bool {
        self.pending > 0
    }

    /// Añade una entrada al historial. El scroll se ancla al final salvo que
    /// el usuario se hubiese deslizado hacia arriba.
    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_historial_de_actividad_respeta_el_tope() {
        let log: ActivityLog = Arc::new(Mutex::new(VecDeque::new()));
        for i in 0..(ACTIVITY_LIMIT + 10) {
            push_activity(&log, format!("linea {i}"));
        }
        let lines = activity_lines(&log);
        assert_eq!(lines.len(), ACTIVITY_LIMIT);
        // Lo más antiguo se descartó; la más nueva queda al final.
        assert_eq!(lines.first().unwrap(), "linea 10");
        assert_eq!(lines.last().unwrap(), "linea 209");
    }

    #[test]
    fn el_scroll_se_clampa_a_lo_que_hay_que_esconder() {
        // Sin nada que ocultar, cualquier desplazamiento es 0.
        assert_eq!(clamp_scroll(5, 3, 10), 0);
        // Se puede subir hasta esconder todo menos lo visible.
        assert_eq!(clamp_scroll(100, 30, 10), 20);
        // Negativo imposible: saturating en los extremos.
        assert_eq!(clamp_scroll(0, 4, 10), 0);
        assert_eq!(clamp_scroll(7, 7, 7), 0);
    }

    #[test]
    fn la_app_arranca_con_bienvenida_y_modelo() {
        let app = App::new("ollama", "llama3");
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.model, "llama3");
        assert_eq!(app.backend_label, "ollama");
        assert!(!app.busy());
        assert!(!app.quit);
        assert!(app.log.is_none());
    }

    #[test]
    fn push_any_entradas_al_historial() {
        let mut app = App::new("ollama", "llama3");
        app.push(Entry::user("hola"));
        app.push(Entry::error("falló"));
        assert_eq!(app.entries.len(), 3);
        assert_eq!(app.entries[1].text, "hola");
        assert_eq!(app.entries[2].role, Role::Error);
    }
}
