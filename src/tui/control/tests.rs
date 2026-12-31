//! Pruebas del control sin terminal: teclas y mensajes aplicados al estado
//! y trabajos recibidos en el canal. Se comprueba lo que ve el usuario (el
//! historial, la cabecera, el overlay), no el estado interno.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, mpsc};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{Control, HELP, apply_key, apply_msg, paste};
use crate::tui::state::{ActivityLog, App, Entry, Job, Msg, Role, activity_lines, push_activity};
use crate::tui::{render, state};

fn ctx() -> (Control, mpsc::Receiver<Job>) {
    let (jobs, rx) = mpsc::channel();
    (
        Control {
            jobs,
            activity: Arc::new(Mutex::new(VecDeque::new())),
            chat: (40, 10),
            root: std::path::PathBuf::from("."),
            music: None,
            signals: Arc::new(crate::signals::Signals::new()),
        },
        rx,
    )
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::CONTROL)
}

fn type_line(app: &mut App, text: &str) {
    for ch in text.chars() {
        app.input.insert(ch);
    }
}

#[test]
fn enter_envia_un_turno_al_worker_y_registra_la_entrada() {
    let (ctx, rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    type_line(&mut app, "hola");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);

    // La entrada queda en el historial y se envía un turno.
    assert_eq!(app.entries[1].text, "hola");
    assert_eq!(app.entries[1].role, Role::User);
    assert_eq!(app.pending, 1);
    assert!(app.input.is_empty());
    match rx.try_recv().expect("envió el turno") {
        Job::Turn(text) => assert_eq!(text, "hola"),
        _ => panic!("se esperaba un turno"),
    }
}

#[test]
fn enter_vacio_no_hace_nada() {
    let (ctx, rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert_eq!(app.pending, 0);
    assert_eq!(app.entries.len(), 1);
    assert!(rx.try_recv().is_err());
    // Solo espacios: tampoco se envía.
    type_line(&mut app, "   ");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert_eq!(app.pending, 0);
    assert_eq!(app.entries.len(), 1);
    assert!(rx.try_recv().is_err());
}

#[test]
fn help_y_comando_desconocido_se_resuelven_sin_worker() {
    let (ctx, rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    type_line(&mut app, "/help");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert_eq!(app.pending, 0);
    assert!(rx.try_recv().is_err());
    let help = &app.entries.last().unwrap().text;
    assert!(help.contains("/provider"), "{help}");
    assert_eq!(help, HELP);

    // Comando desconocido: error en el historial, sin job.
    app.input.clear();
    type_line(&mut app, "/foo");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert_eq!(app.pending, 0);
    assert!(rx.try_recv().is_err());
    let last = app.entries.last().unwrap();
    assert_eq!(last.role, Role::Error);
    assert!(last.text.contains("/foo"), "{}", last.text);
}

#[test]
fn salir_con_exit_ctrl_c_y_ctrl_d() {
    let (ctx, _rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    type_line(&mut app, "/exit");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert!(app.quit);

    let mut app = App::new("ollama", "llama3");
    apply_key(&mut app, &ctrl(KeyCode::Char('\u{3}')), &ctx);
    assert!(app.quit);

    let mut app = App::new("ollama", "llama3");
    apply_key(&mut app, &ctrl(KeyCode::Char('c')), &ctx);
    assert!(app.quit);

    let mut app = App::new("ollama", "llama3");
    apply_key(&mut app, &ctrl(KeyCode::Char('d')), &ctx);
    assert!(app.quit);

    // /salir es alias de /exit.
    let mut app = App::new("ollama", "llama3");
    type_line(&mut app, "/salir");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert!(app.quit);
}

#[test]
fn edicion_de_texto_con_teclas() {
    let (ctx, _rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    apply_key(&mut app, &key(KeyCode::Char('a')), &ctx);
    apply_key(&mut app, &key(KeyCode::Char('b')), &ctx);
    assert_eq!(app.input.text(), "ab");
    // Letra sola no sale: solo Ctrl+C sale.
    assert!(!app.quit);
    apply_key(&mut app, &key(KeyCode::Backspace), &ctx);
    assert_eq!(app.input.text(), "a");
    apply_key(&mut app, &ctrl(KeyCode::Char('w')), &ctx);
    assert_eq!(app.input.text(), "");
    type_line(&mut app, "algo");
    apply_key(&mut app, &ctrl(KeyCode::Char('u')), &ctx);
    assert!(app.input.is_empty());

    // El cursor manda: escribir tras Home+Right inserta en medio.
    type_line(&mut app, "xy");
    apply_key(&mut app, &key(KeyCode::Home), &ctx);
    apply_key(&mut app, &key(KeyCode::Right), &ctx);
    apply_key(&mut app, &key(KeyCode::Char('Z')), &ctx);
    assert_eq!(app.input.text(), "xZy");
    apply_key(&mut app, &key(KeyCode::End), &ctx);
    apply_key(&mut app, &key(KeyCode::Delete), &ctx);
    assert_eq!(app.input.text(), "xZy");
    apply_key(&mut app, &key(KeyCode::Left), &ctx);
    apply_key(&mut app, &key(KeyCode::Delete), &ctx);
    assert_eq!(app.input.text(), "xZ");
}

#[test]
fn pgup_pgdown_desplazan_el_historial_con_tope() {
    let (ctx, _rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    for i in 0..30 {
        app.push(Entry::user(format!("entrada {i}")));
    }
    let total = render::line_count(&app.entries, ctx.chat.0 as usize);
    let page = ctx.chat.1 as usize;
    assert!(total > 2 * page, "prueba sin líneas suficientes");

    // Una página hacia atrás; repetido, se clampa al máximo escondible.
    apply_key(&mut app, &key(KeyCode::PageUp), &ctx);
    assert_eq!(app.scroll, page);
    for _ in 0..(total / page + 1) {
        apply_key(&mut app, &key(KeyCode::PageUp), &ctx);
    }
    assert_eq!(app.scroll, total - page);
    // Una página hacia adelante.
    apply_key(&mut app, &key(KeyCode::PageDown), &ctx);
    assert_eq!(app.scroll, total - 2 * page);
    // Bajando de más no baja de cero.
    for _ in 0..(total / page + 1) {
        apply_key(&mut app, &key(KeyCode::PageDown), &ctx);
    }
    assert_eq!(app.scroll, 0);
}

#[test]
fn el_overlay_de_log_se_abre_con_la_actividad_y_esc_lo_cierra() {
    let (ctx, _rx) = ctx();
    let mut app = App::new("ollama", "llama3");
    push_activity(&ctx.activity, "primera".to_string());
    push_activity(&ctx.activity, "segunda".to_string());
    app.log = Some(vec!["x".to_string()]);
    apply_key(&mut app, &key(KeyCode::Esc), &ctx);
    assert!(app.log.is_none());

    type_line(&mut app, "/log");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    let lines = app.log.expect("/log abrió el overlay");
    assert_eq!(lines, vec!["primera".to_string(), "segunda".to_string()]);

    // Con la actividad al tope, el overlay refleja exactamente lo retenido.
    for i in 0..state::ACTIVITY_LIMIT {
        push_activity(&ctx.activity, format!("extra {i}"));
    }
    app.log = None;
    type_line(&mut app, "/log");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    let lines = app.log.expect("/log reabrió el overlay");
    assert_eq!(lines.len(), state::ACTIVITY_LIMIT);
    assert!(
        lines.last().unwrap().contains("extra"),
        "{:?}",
        lines.last().unwrap()
    );
}

#[test]
fn los_mensajes_del_worker_actualizan_el_estado() {
    let activity: ActivityLog = Arc::new(Mutex::new(VecDeque::new()));
    let mut app = App::new("ollama", "llama3");
    app.pending = 2;
    apply_msg(&mut app, Msg::ModelChanged("nuevo".to_string()), &activity);
    assert_eq!(app.model, "nuevo");
    apply_msg(&mut app, Msg::Info("listo".to_string()), &activity);
    apply_msg(&mut app, Msg::Reply("respuesta".to_string()), &activity);
    apply_msg(&mut app, Msg::Error("falló".to_string()), &activity);
    assert_eq!(app.entries.len(), 4);
    assert_eq!(app.entries[1].role, Role::System);
    assert_eq!(app.entries[2].role, Role::Assistant);
    assert_eq!(app.entries[3].role, Role::Error);
    assert!(app.entries[2].text.contains("respuesta"));
    apply_msg(&mut app, Msg::Done, &activity);
    assert_eq!(app.pending, 1);
    apply_msg(&mut app, Msg::Done, &activity);
    assert_eq!(app.pending, 0);
    apply_msg(&mut app, Msg::Activity("pensando".to_string()), &activity);
    assert_eq!(app.activity, "pensando");
    assert_eq!(activity_lines(&activity), vec!["pensando".to_string()]);
    apply_msg(&mut app, Msg::WorkerStopped, &activity);
    assert!(app.quit);
}

#[test]
fn paste_inserta_texto_en_la_entrada() {
    let mut app = App::new("ollama", "llama3");
    paste(&mut app, "hola mundo");
    assert_eq!(app.input.text(), "hola mundo");
    paste(&mut app, "!");
    assert_eq!(app.input.text(), "hola mundo!");
    paste(&mut app, "");
    assert_eq!(app.input.text(), "hola mundo!");
}

#[test]
fn canal_cerrado_da_error_en_el_historial_y_sale() {
    let (jobs, rx) = mpsc::channel();
    drop(rx);
    let ctx = Control {
        jobs,
        activity: Arc::new(Mutex::new(VecDeque::new())),
        chat: (40, 10),
        root: std::path::PathBuf::from("."),
        music: None,
        signals: Arc::new(crate::signals::Signals::new()),
    };
    let mut app = App::new("ollama", "llama3");
    type_line(&mut app, "hola");
    apply_key(&mut app, &key(KeyCode::Enter), &ctx);
    assert!(app.quit);
    let last = app.entries.last().unwrap();
    assert_eq!(last.role, Role::Error);
    assert!(last.text.contains("agente"), "{}", last.text);
}
