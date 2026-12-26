//! Control de la app del TUI: teclas, pegado y mensajes del worker aplicados
//! al estado. Todo ocurre en el hilo principal sin tocar la terminal salvo
//! el envío por canal de trabajo ([`Control::jobs`]), así que se prueba sin
//! TTY.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::tui::panel::Snapshot;
use crate::tui::render;
use crate::tui::state::{
    ActivityLog, App, Command, Entry, Job, Msg, activity_lines, clamp_scroll, classify,
    push_activity,
};

/// Dependencias del control desde el hilo principal.
pub struct Control {
    /// Canal de trabajo: cada `send` es un job para el worker.
    pub jobs: Sender<Job>,
    /// Historial de actividad compartido (lo lee el overlay `/log`).
    pub activity: ActivityLog,
    /// Ancho y alto de la zona de chat (PgUp/PgDn desplazan una página).
    pub chat: (u16, u16),
    /// Raíz del workspace: de ahí se leen MCP, skills y agenda (Ctrl+R).
    pub root: PathBuf,
}

/// Lista de comandos del TUI para `/help`.
pub const HELP: &str = "\
/help muestra esta ayuda
/exit (o /salir) termina el TUI
/new (o /nuevo) limpia el historial del agente
/info hardware, modelos y estado
/models (o /modelos) catálogo del servidor
/memory (o /memoria) últimos recuerdos
/improve (o /mejorar) auto-mejora acotada
/code [on|off] (o /codigo) reglas del proyecto al generar código
/model <nombre> cambia el modelo activo
/provider ... cambia de proveedor: list, test [nombre], save <nombre>,
             <nombre> o <tipo> <url> [token-key]
/goal <texto> persigue una meta con lote
/log actividad reciente (Esc cierra)";

/// Aplica una tecla del usuario: edición, navegación, comandos o salir.
pub fn apply_key(app: &mut App, key: &KeyEvent, ctx: &Control) {
    if key.code == KeyCode::Char('\u{3}') {
        // Ctrl+C en modo raw llega como carácter 3, no como Char('c').
        app.quit = true;
        return;
    }
    match key.code {
        KeyCode::Char(c) if key.modifiers.contains(KeyModifiers::CONTROL) => match c {
            'c' | 'd' => app.quit = true,
            'w' => app.input.delete_word(),
            'u' => app.input.clear(),
            'b' => app.show_panel = !app.show_panel,
            'r' => app.panel = Snapshot::collect(&ctx.root),
            _ => {}
        },
        KeyCode::Char(c) => app.input.insert(c),
        KeyCode::Enter => submit(app, ctx),
        KeyCode::Backspace => app.input.backspace(),
        KeyCode::Delete => app.input.delete(),
        KeyCode::Left => app.input.move_left(),
        KeyCode::Right => app.input.move_right(),
        KeyCode::Home => app.input.home(),
        KeyCode::End => app.input.end(),
        KeyCode::PageUp => {
            let visible = ctx.chat.1 as usize;
            let total = render::line_count(&app.entries, ctx.chat.0 as usize);
            app.scroll = clamp_scroll(app.scroll + visible, total, visible);
        }
        KeyCode::PageDown => {
            app.scroll = app.scroll.saturating_sub(ctx.chat.1 as usize);
        }
        KeyCode::Esc => app.log = None,
        _ => {}
    }
}

/// Inserta texto pegado (evento Paste) en la entrada como si se tecleara.
pub fn paste(app: &mut App, text: &str) {
    for ch in text.chars() {
        app.input.insert(ch);
    }
}

/// Aplica un mensaje del worker al estado (solo hilo principal).
pub fn apply_msg(app: &mut App, msg: Msg, activity: &ActivityLog) {
    match msg {
        Msg::Activity(line) => {
            push_activity(activity, line.clone());
            app.activity = line;
        }
        Msg::Info(text) => app.push(Entry::system(text)),
        Msg::Reply(text) => app.push(Entry::assistant(text)),
        Msg::Error(text) => app.push(Entry::error(text)),
        Msg::ModelChanged(model) => app.model = model,
        Msg::Done => app.pending = app.pending.saturating_sub(1),
        Msg::WorkerStopped => app.quit = true,
    }
}

/// Envía lo escrito con Enter: comando local resuelto aquí o job al worker.
fn submit(app: &mut App, ctx: &Control) {
    let text = app.input.text().trim().to_string();
    app.input.clear();
    if text.is_empty() {
        return;
    }
    match classify(&text) {
        Command::Turn(line) => {
            app.push(Entry::user(line.clone()));
            dispatch(app, ctx, Job::Turn(line));
        }
        Command::Exit => app.quit = true,
        Command::Help => app.push(Entry::system(HELP)),
        Command::New => dispatch(app, ctx, Job::New),
        Command::Info => dispatch(app, ctx, Job::Info),
        Command::Models => dispatch(app, ctx, Job::Models),
        Command::Memory => dispatch(app, ctx, Job::Memory),
        Command::Improve => dispatch(app, ctx, Job::Improve),
        Command::Code(arg) => dispatch(app, ctx, Job::Code(arg)),
        Command::Model(name) => dispatch(app, ctx, Job::Model(name)),
        Command::Provider(rest) => dispatch(app, ctx, Job::Provider(rest)),
        Command::Goal(text) => dispatch(app, ctx, Job::Goal(text)),
        Command::Log => app.log = Some(activity_lines(&ctx.activity)),
        Command::Unknown(cmd) => app.push(Entry::error(format!(
            "comando desconocido: {cmd} · /help lista los comandos"
        ))),
    }
}

/// Encola un job al worker; si el canal está cerrado, error y salida.
fn dispatch(app: &mut App, ctx: &Control, job: Job) {
    if ctx.jobs.send(job).is_err() {
        // El worker ya no escucha: no hay nada que encolar.
        app.push(Entry::error("el hilo del agente ya no responde"));
        app.quit = true;
        return;
    }
    app.pending += 1;
}

#[cfg(test)]
mod tests;
