//! Bucle del hilo trabajador del TUI: ejecuta los jobs en secuencia y
//! devuelve los resultados como [`Msg`]. El [`Agent`] vive aquí (es `Send`
//! pero exige `&mut self`, nunca `Arc<Mutex<Agent>>`), junto con un clon de
//! `Arc<Orchestra>` para los comandos de solo lectura y el cambio en caliente
//! de proveedor/modelo.
//!
//! Nada de `println!`/`eprintln!` aquí: el stderr del proceso está redirigido
//! al log del TUI, así que los textos se devuelven por el canal.

mod quiet;
mod switch;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};

use crate::agent::Agent;
use crate::daemon_lock::DaemonLock;
use crate::info;
use crate::orchestra::Orchestra;
use crate::tui::state::{Job, Msg};
use switch::{code_command, model_command, provider_command};

/// Ejecuta jobs hasta que el canal de trabajo se cierra (el hilo principal suelta
/// el sender al salir). Los errores se envían como [`Msg::Error`], nunca panean.
pub fn run(
    agent: Agent,
    orchestra: Arc<Orchestra>,
    model: String,
    goal_attempts: usize,
    rx: Receiver<Job>,
    tx: Sender<Msg>,
) {
    let mut worker = Worker {
        agent,
        orchestra,
        model,
        goal_attempts,
    };
    while let Ok(job) = rx.recv() {
        worker.handle(job, &tx);
        worker.send(&tx, Msg::Done);
    }
    worker.send(&tx, Msg::WorkerStopped);
}

struct Worker {
    agent: Agent,
    orchestra: Arc<Orchestra>,
    /// Modelo activo: lo actualizan `/model` y los `/provider` que cambian.
    model: String,
    goal_attempts: usize,
}

impl Worker {
    fn send(&self, tx: &Sender<Msg>, msg: Msg) {
        // Si el hilo principal ya salió, el receptor está cerrado: ignorar.
        let _ = tx.send(msg);
    }

    fn handle(&mut self, job: Job, tx: &Sender<Msg>) {
        match job {
            Job::Turn(text) => match self.agent.run(&text) {
                Ok(answer) => self.send(tx, Msg::Reply(answer)),
                Err(err) => self.send(tx, Msg::Error(format!("error: {err:#}"))),
            },
            Job::New => {
                self.agent.reset();
                self.orchestra.signals.reset_session();
                self.send(tx, Msg::Info("historial limpio".to_string()));
            }
            Job::Improve => match self.agent.improve() {
                Ok(()) => self.send(tx, Msg::Info("auto-mejora completada".to_string())),
                Err(err) => self.send(tx, Msg::Error(format!("error: {err:#}"))),
            },
            Job::Code(arg) => {
                let message = code_command(&mut self.agent, &self.orchestra, &arg);
                self.send(tx, Msg::Info(message));
            }
            Job::Model(name) => {
                let (message, changed) =
                    model_command(&mut self.agent, &self.orchestra, &name, &self.model);
                self.finish_switch(tx, message, changed);
            }
            Job::Provider(rest) => {
                let (message, changed) =
                    provider_command(&mut self.agent, &self.orchestra, &rest, &self.model);
                self.finish_switch(tx, message, changed);
            }
            Job::Goal(text) => self.goal(tx, &text),
            Job::Info => self.send(tx, Msg::Info(info::block(&self.orchestra))),
            Job::Models => {
                let text =
                    quiet::models_text(&self.orchestra.models(), &self.orchestra.backend().url);
                self.send(tx, Msg::Info(text));
            }
            Job::Memory => {
                let text = match self.orchestra.memory.lock() {
                    Ok(memory) => quiet::memory_text(&memory.list(None, 20)),
                    Err(_) => "memoria no disponible".to_string(),
                };
                self.send(tx, Msg::Info(text));
            }
        }
    }

    /// Registra el cambio de modelo (para la cabecera) y muestra el resultado.
    fn finish_switch(&mut self, tx: &Sender<Msg>, message: String, changed: Option<String>) {
        if let Some(model) = changed {
            // La cabecera y el worker comparten el nuevo modelo: se copia.
            self.send(tx, Msg::ModelChanged(model.clone()));
            self.model = model;
        }
        self.send(tx, Msg::Info(message));
    }

    /// `/goal <texto>`: lock de daemon, recuperación de interrumpidas y lote.
    fn goal(&mut self, tx: &Sender<Msg>, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            self.send(tx, Msg::Error("uso: /goal <texto>".to_string()));
            return;
        }
        match DaemonLock::acquire(self.orchestra.workspace.root()) {
            // El lock vive toda la operación: un daemon no pisa esta meta.
            Ok(_lock) => {
                if let Err(err) = self.orchestra.goal.recover_interrupted() {
                    self.send(tx, Msg::Error(format!("error: {err:#}")));
                    return;
                }
                match self.agent.pursue(text, self.goal_attempts) {
                    Ok(answer) => self.send(tx, Msg::Reply(answer)),
                    Err(err) => self.send(tx, Msg::Error(format!("error: {err:#}"))),
                }
            }
            Err(err) => self.send(tx, Msg::Error(format!("error: {err:#}"))),
        }
    }
}
