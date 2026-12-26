//! TUI del agente (ratatui): la activa `--tui` en `crate::cli`.
//!
//! El hilo principal conduce la terminal, el input y el render (`run`); el
//! worker (`worker`) es dueño del `Agent` y recibe trabajos por mpsc. La
//! clasificación de comandos y el buffer de entrada son puros; el control de
//! teclado y mensajes (`control`) tampoco toca la terminal, así que todo se
//! prueba sin TTY. `stderr` captura la actividad del agente como mensajes.

mod commands;
mod control;
mod input;
mod music;
mod panel;
mod render;
mod run;
mod state;
mod stats;
mod stderr;
mod worker;

pub use run::run;
