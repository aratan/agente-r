//! Bucle principal del TUI: monta la terminal, lanza el worker y el lector de
//! stderr, y alterna entre dibujar, leer eventos de teclado y aplicar los
//! mensajes del worker hasta salir (Ctrl+C/Ctrl+D, `/exit` o fin del worker).

use std::collections::VecDeque;
use std::io::IsTerminal;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, bail};
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind,
};
use ratatui::crossterm::execute;

use crate::agent::Agent;
use crate::orchestra::Orchestra;
use crate::tui::control::{self, Control};
use crate::tui::panel::Snapshot;
use crate::tui::music::Player;
use crate::tui::state::{ActivityLog, App, Job, Msg};
use crate::tui::stats::Stats;
use crate::tui::{render, stderr, worker};

/// Espera entre sondeos de eventos para vaciar el canal de mensajes.
const POLL: Duration = Duration::from_millis(50);

/// Arranca la TUI con un agente ya construido y vuelve al salir.
pub fn run(
    agent: Agent,
    orchestra: Arc<Orchestra>,
    model: String,
    goal_attempts: usize,
) -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        bail!("--tui necesita una terminal interactiva (stdin y stdout)");
    }
    let backend_label = orchestra.backend().label();
    // El worker se queda el `orchestra`: los recursos se leen antes.
    let root = orchestra.workspace.root().to_path_buf();
    let signals = orchestra.signals.clone();
    let snapshot = Snapshot::collect(&root);
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let (msg_tx, msg_rx) = mpsc::channel::<Msg>();
    let worker_tx = msg_tx.clone();
    let worker_model = model.clone();
    std::thread::spawn(move || {
        worker::run(
            agent,
            orchestra,
            worker_model,
            goal_attempts,
            job_rx,
            worker_tx,
        );
    });

    let mut terminal = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableBracketedPaste);
    // Música: su hilo avisa por el mismo canal que el worker.
    let music = Player::new(msg_tx.clone());
    // El stderr del agente y del worker se pinta como actividad de la franja.
    let capture = stderr::capture(msg_tx);
    let activity: ActivityLog = Arc::new(Mutex::new(VecDeque::new()));
    let mut app = App::new(backend_label, &model);
    app.panel = snapshot;
    app.stats = Stats::open(&root);
    let mut ctx = Control {
        jobs: job_tx,
        activity,
        chat: (80, 20),
        root,
        music: Some(music),
        signals,
    };

    let result = drive(&mut terminal, &mut app, &mut ctx, &msg_rx);

    // Los totales del proyecto se guardan al salir, pase lo que pase.
    app.stats.save_quiet();
    drop(capture);
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    result
}

/// Alterna dibujo, teclado y mensajes del worker hasta pedir salir.
fn drive(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    ctx: &mut Control,
    msg_rx: &mpsc::Receiver<Msg>,
) -> Result<()> {
    loop {
        while let Ok(msg) = msg_rx.try_recv() {
            control::apply_msg(app, msg, &ctx.activity);
        }
        // Tiempo trabajado: solo suma mientras hay trabajo en vuelo.
        app.stats.tick(app.busy());
        // Columna derecha: estado vivo de las tareas delegadas.
        app.panel.set_signals(&ctx.signals.list(None));
        if app.quit {
            break;
        }
        let size = terminal.size()?;
        let frame = ratatui::layout::Rect::new(0, 0, size.width, size.height);
        let inner = render::chat_inner(frame, app.show_panel);
        ctx.chat = (inner.width, inner.height);
        terminal.draw(|frame| {
            render::render(app, frame.area(), frame.buffer_mut());
        })?;
        if event::poll(POLL)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    control::apply_key(app, &key, ctx);
                }
                Event::Paste(text) => control::paste(app, &text),
                _ => {}
            }
        }
    }
    Ok(())
}
